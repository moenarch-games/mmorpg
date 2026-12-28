# MMORPG architecture

## Scope

The scaling unit is an authoritative zone. Each zone runs one deterministic physics world on one writer; hosts distribute independent zones. Rendering consumes visible state. Neither a renderer nor a placement service decides gameplay outcomes.

## Scaling model

```text
                         control plane
                  zone directory / placement
                    leases + fencing epochs
                           /      \
                          /        \
                         v          v
                 zone host A     zone host B
                ┌────────────┐   ┌────────────┐
client ────────▶│ game-server│   │ game-server│◀──────── client
                │ MatchHost  │   │ MatchHost  │
                │ zone 10    │   │ zone 11    │
                └─────┬──────┘   └─────┬──────┘
                      v                v
                 mmorpg-core      mmorpg-core
                      |                |
                      v                v
               Physics Engine    Physics Engine
```

A zone is a single-writer authoritative simulation. A host may own many zones and the fleet may contain many hosts. Cross-zone movement transfers authority at a deterministic boundary using a unique transfer ID plus source/destination lease epochs. Two hosts must never concurrently own the same zone epoch. This deliberately avoids shared mutable physics across machines. Horizontal scale comes from more zones, more zone hosts, bounded per-zone populations, player-scoped interest projections, and later evidence-driven zone splitting ([logical-zone partitioning](#logical-zone-partitioning)).

1. one zone has one active authority lease;
2. one `game-server::MatchRuntime` drives that zone;
3. one process can host many zones through `MatchHost`;
4. more processes add more independent zone capacity;
5. a routing/control-plane layer tells clients and operators which host owns each zone;
6. cross-zone handoff moves player authority only after the destination accepts the transfer.

`MAX_PLAYERS_PER_ZONE` is a safety bound, not a performance claim. Capacity changes require deterministic workload evidence. Large cities, raids, or crowded world events should eventually be handled by measured spatial/instance partitioning rather than silently increasing one process's bound.

## Ownership and dependency direction

The control plane imports core domain identifiers, but never holds or mutates a `ZoneSimulation`. `game-server` continues to own session sequencing, ticks, reconnect, replay, recovery and transport. MMO composition must not fork these implementations.

What each crate owns, and what it must not do, is stated in its `src/lib.rs` header; [AGENTS.md](../AGENTS.md#layout) indexes the crates, and `mmorpg-game-server/tests/dependency_boundary.rs` asserts the dependency boundaries over the resolved `cargo metadata` graph.

## Authority and time

An authority grant is `(zone_id, host_id, epoch)`. Its expiry is renewable metadata, not identity. Renewal cannot change the meaning of a handoff ticket. Reassignment always advances the epoch; failed deadline/epoch validation leaves directory state untouched.

Two clocks have different purposes. Simulation ticks advance deterministic gameplay and stop when a zone stalls; control-plane time is a monotonic real clock that advances lease validity even then, so a frozen or partitioned host's lease runs out and the zone can be granted to another host under a higher epoch. A host therefore never queries the database in the simulation hot loop: it checks a locally cached, bounded permit against its own monotonic clock before admission, ticks and publication, and stops when the permit cannot be renewed. Revocation never depends on a message reaching a partitioned old host, and the higher epoch fences any write it still attempts.

The simulation rate is one constant, `mmorpg_core::TICK_HZ` = 60 (#379); gameplay durations are authored in milliseconds and speeds in units per second, and converted to ticks in one place.

### Technical decisions

The owner's 2026-10-17 `/tech-steer` choices are recorded in full, with their refinements, in [the technical decisions](decisions/tech-steer.md). Later technical decisions are [ADRs](adr/).

| ID | Decision | Status |
| --- | --- | --- |
| [TECH-001](decisions/tech-steer.md#tech-001--postgresql-for-production-zone-ownership) | PostgreSQL holds zone leases, host assignments and fencing epochs | Implemented: the PostgreSQL directory of the durable host |
| [TECH-002](decisions/tech-steer.md#tech-002--shared-postgresql-deployment-for-durable-characters) | Durable characters share that PostgreSQL deployment, behind separate roles | Implemented |
| [TECH-003](decisions/tech-steer.md#tech-003--postgresql-replay-journal-and-s3-compatible-zone-checkpoints) | A PostgreSQL replay journal and S3-compatible zone checkpoints | Superseded in part by [ADR 0023](adr/0023-hot-zone-state-cold-database.md): hot state in memory, cold state in the database |
| [TECH-004](decisions/tech-steer.md#tech-004--bounded-durable-journaling-through-checkpoint-store-outages) | A zone keeps running on a bounded journal while checkpoint storage is down | Superseded in part by ADR 0023 |
| [TECH-005](decisions/tech-steer.md#tech-005--atomically-commit-reward-journals-and-character-progression) | Rewards and character progression commit in one transaction | Superseded in part by ADR 0023 |
| [TECH-006](decisions/tech-steer.md#tech-006--co-locate-global-character-queries-with-zone-coordination-initially) | Character queries and zone coordination start in one backend process | Implemented |
| [TECH-007](decisions/tech-steer.md#tech-007--direct-client-connections-to-authoritative-zone-hosts) | Clients connect directly to the authoritative zone host the directory names | Implemented by [ADR 0018](adr/0018-authorized-global-zone-routing.md); the record also holds the private-world invitation refinements |
| [TECH-008](decisions/tech-steer.md#tech-008--hybrid-procedural-and-blender-authored-greyhaven-world) | Procedural terrain and nature, Blender-authored structures | Standing direction |
| [TECH-009](decisions/tech-steer.md#tech-009--non-destructive-edits-layered-over-procedural-world-generation) | Designer edits are stored as overrides over the procedural base | Standing direction |
| [TECH-010](decisions/tech-steer.md#tech-010--separate-outpost-placement-authoring-program) | A separate Outpost placement program | Replaced on 2026-10-19 by Blender with an import/export adapter ([layout editor](WORLD_LAYOUT_EDITOR.md)) |

## Zone gameplay and physical content

A zone's content is immutable, validated data: `ZoneDefinition` (gravity, the spawn grid, ordered static colliders and terrain) and `ZoneContent` (that definition plus named areas, creature templates and spawns, NPCs and the other gameplay tables), validated once by `ZoneContent::new` and identified by its content hash ([ADR 0006](adr/0006-merge-safe-format-identities.md)). Greyhaven Vale (`mmorpg_greyhaven::greyhaven_vale`) is the starter zone; what it holds is in [the starter zone](STARTER_ZONE.md) and [CONTEXT.md](../CONTEXT.md).

Coordinates are integer simulation units, 100 per metre, Y up, and a zone advances `TICK_HZ` = 60 ticks per second. The physical world is Physics Engine's, behind `sim-foundation`'s physics module: the original valley is a flat floor, the outer hills a heightfield, and players and creatures are upright capsules whose `f32` positions are authoritative and read by gameplay as rounded whole units. How a body runs, jumps, rolls and climbs is `sim-movement`'s. The detail is in the headers of [`sim-foundation`'s physics](../crates/sim-foundation/src/physics.rs), [`sim-movement`](../crates/sim-movement/src/lib.rs) and [`mmorpg-core`](../crates/mmorpg-core/src/lib.rs), and in [physics backends](PHYSICS_AB.md) and [static collision](STATIC_COLLISION.md).

Gameplay additions belong in core as typed intent commands with server-owned preconditions and outcomes. An ability should validate its actor, target, range/visibility, cooldown and resource cost against the authoritative tick. Cooldowns, auras and every later authoritative field must enter canonical recovery before those features ship, as unit health, AI state and the zone RNG already have. Session-local `PlayerId` must not become an account, character or cross-zone entity identifier. Durable character IDs and their authorization mapping remain a prerequisite to live handoffs.

Interest uses a zone-owned XZ spatial index of every visible unit (players, living creatures, corpses and NPCs) followed by the exact inclusive distance rule (45 m). Nine neighboring cells, each one radius wide, supply candidates. A deterministic priority cap then keeps at most `MAX_VISIBLE_ENTITIES` (64) records: the viewer first, its current target next, then ascending `(squared XZ distance, kind, id)`. The protocol packs as many of them as fit one datagram in that order (48 without events); distant relevant units are omitted by priority, never by transport truncation. Admission, removal, despawns, respawns and released spirits update the index immediately, each successful physics tick moves the memberships whose cell changed (a corpse keeps its cell), and recovery rebuilds it from authoritative positions. Creature aggro and assist searches query the same index instead of scanning every player. The index is derived state and never enters canonical snapshots. This is a relevance policy, not line-of-sight or stealth authorization. Future visibility rules must remain server-owned. See [deterministic workload evidence](INTEREST_WORKLOADS.md) for query work, snapshot bytes, parity checks and dense-zone limitations.

## Presentation scenery

`mmorpg-scenery` derives the clients' scenery (props, roads, water, relief and the terrain grid) from core content. Its relief is drawn on top of the physical ground and never feeds back into gameplay; [its crate header](../crates/mmorpg-scenery/src/lib.rs) states the rules, and the Outpost's [authored relief field](RELIEF_AUTHORING.md) has its own guide.

## Units, combat and creature AI

A unit is an `EntityRef` (player, creature, minion or NPC), ordered by kind and then ID, and a zone advances in the fixed order documented on `ZoneSimulation::advance_tick`. Randomness comes from seeded streams that mix in a secret per-world seed kept in canonical snapshots, so a client holding the public content cannot predict rolls (#1111, Atlas 2.1.i1111). The gameplay rules live in `mmorpg-core` and the `sim-*` crates: [CONTEXT.md](../CONTEXT.md) locates each capability, and [ADR 0025](adr/0025-one-fight-core.md) describes the fresh fight core.

## Snapshots and compatibility

Canonical and player-visible snapshots have separate scope tags:

- canonical snapshots contain the content revision (its content hash), both RNG states, the world seed (#1111), every player's position and velocity, facing, forward/strafe intent, pending jump, last sequence, spawn slot, inventory with its revision/change tick, copper, level, XP, health, target, queued swing, swing/combat/regeneration timers, pending intents with the dropped-intent flag and this tick's events, and every creature's level, health, facing, position and velocity, life cycle (alive, corpse or despawned with its death tick), AI state with timers and wander destination, threat table, swing and combat timers, tap and remaining corpse rewards;
- player-visible snapshots contain the viewer's own ID, the content revision, the receiving player's acknowledged command sequence, the viewer's exact health, level, XP, copper, flags and target, the target's own target, inventory revision and an optional complete self bag, complete optional selected-corpse loot sheet, this tick's events for the viewer, and priority-ordered entities (players, creatures and NPCs) with kind, ID, appearance, compact `i16` position, presentation velocity (saturated to `i8`), facing, level, health percent and flags.

The current MMO projection policy retains `MAX_PLAYER_PROJECTION_BYTES` (1,077), the measured 1,161-byte datagram floor minus the 20-byte session header and a 64-byte margin. The encoder writes sections in fixed priority (header, self with its ability state, target with the target's cast and auras, optional bag, optional loot, events) and then packs entities by relevance until that budget is used; the viewer and its target always fit. See [PROTOCOL.md](PROTOCOL.md#datagram-byte-budget). `game-server` fragments session frames larger than the connection's datagram size, and the native client reassembles them. A future projection expansion can revise the MMO budget independently of this transport mechanism.

Recovering while airborne, mid-run, with a pending jump or in the middle of a fight must reproduce the continuation exactly. Restoring only positions and zeroing velocity is insufficient.

**Content-addressed checkpoint rule.** Canonical snapshots reference their content by revision (a hash of the content) instead of embedding it. `ZoneSimulation::from_snapshot(snapshot, content)` fails closed unless the supplied `ZoneContent` has exactly that identity, so restoring can never silently substitute a newer scene or creature table, and checkpoints no longer carry the collider table. A recovering host must therefore obtain the identical content; hosts that build the zone set from their compiled-in content, as the standalone host and graceful recovery do, satisfy this. Durable checkpoints need a content store that guarantees exact availability of every revision still referenced before content can be published independently of host builds. Changing any content table, colliders included, changes the revision, so old checkpoints are refused rather than continued divergently.

Snapshots, commands and checkpoints carry one wire identity, the 24-bit `mmorpg_protocol::PROTOCOL_ID`, a compile-time hash of the wire layout description and byte fixtures that moves with any layout change; other identities are rejected explicitly and there is no migration ([ADR 0006](adr/0006-merge-safe-format-identities.md), [ADR 0012](adr/0012-derived-protocol-id.md)).

The big-endian visible format is documented in [PROTOCOL.md](PROTOCOL.md). Rust and browser tests read the same golden fixtures. Decoders reject a wrong scope or protocol ID, excessive counts, unknown codes, truncation and trailing bytes. Recovery validates canonical unit state against the content. Canonical state must never be sent to browser clients.

## Native client and graphics

`mmorpg-client` is a native Rust executable using winit 0.30.13 and wgpu 30.0.1. It renders with [render-engine](https://github.com/moritzbrantner/render-engine) (followed at `main`; lighting, sky, shadows and tone mapping measured against Bevy, #529) and keeps 3d-lab `three-d-core` geometry, `three-d-camera` matrices and `three-d-projective` presentation picking on the CPU. Server crates do not depend on the desktop/GPU stack.

Tauri is reserved for a future launcher/account/settings shell. The immediate game loop needs a native GPU surface, input and session ownership; adding a webview does not supply these capabilities. See [the native client decision](adr/0001-native-client.md) and [run instructions](NATIVE_CLIENT.md).

The client validates the shared `game-server` session envelope and MMO snapshot protocol, zone ID, content revision, viewer ID and local player presence. TLS uses the system trust store or an explicitly pinned development certificate. No certificate-verification bypass is provided. A third-person orbit camera (mouse drag orbits, wheel zooms) supplies the facing: while a movement key is held, the character's facing intent follows the camera yaw. Movement intent is sent on change (facing-only changes at most once per server tick) and resent at 20 Hz, with monotonic command sequences; focus loss sends a stopped state. Jump is sent once per key press and never replayed after resume. The server alone decides positions, jumps and collision results.

A bounded watch channel carries the latest network state to the window; a 32-snapshot presentation history interpolates in server ticks. A classified transport interruption or lack of advancing snapshots triggers one bounded resume attempt; terminal protocol/content failures stop the session. The window owns shutdown of its network worker, including cancellation during resume. Closing the client stops its task and connection. Resize/minimize handling avoids zero-sized GPU surfaces. The renderer has two pipelines sharing one camera binding and a depth buffer: an indexed, vertex-coloured mesh pipeline for the `mmorpg-scenery` terrain grid (2 m vertices over ±200 m) and the lake surface, and lit instanced boxes for prop blockouts (uploaded once) and units (every frame). Every structure's first box is its exact core collider, so what players see matches what blocks them. Units render at their physics position plus the presentation relief under them. The far plane is 600 m against a sky clear colour, without fog. Units face their projected heading, interpolated along the shorter arc. The shared presenter requests imported characters and wildlife as their art arrives and supplies meshes for units with procedural art. Tab, F and R turn the latest projection into `SelectTarget`, `StartAttack`/`StopAttack` and `ReleaseSpirit` intents, 1–4 into `UseAbility` for the class chosen with `--class`/`--sex` (sent as `ChooseClass` after joining), and Escape into `CancelCast` while casting; the window title shows health, resource, cast progress, combat state and target. Creature and NPC names come from the compiled-in zone content by the projection's appearance ID.

The native client supports fresh anonymous sessions and in-process resume through `game-server`'s shared reconnect route. Tokens remain private in memory and are replaced only by the server's welcome. A resumed welcome must preserve the player and advance the connection epoch with a new token. The client retains its highest sent command sequence, sends a stopped intent, and waits for its acknowledgement in a valid world snapshot before resuming current input. Every published client update carries the connection epoch so watch-channel coalescing cannot suppress the interpolation reset. Failed or cancelled attempts consume the local resume permission, preventing retries with potentially rotated credentials. No fallback creates a new player.

The reconnect attempt is bounded by the smaller of ten seconds and the advertised grace duration. A 250 ms settle delay allows the old close to reach the server; this is best effort because the session protocol has no disconnect acknowledgement. Only timeouts/local transport loss qualify automatically; server application rejection and protocol errors are terminal. This does not promise recovery from server restarts, account persistence, or expired sessions. The browser's online mode (`OnlineZoneSource`) follows the same session and resume rules against the same host; see [the browser client guide](BROWSER_CLIENT.md#online-mode).

## Browser presentation

The presentation path is:

```text
snapshot bytes → strict decoder → ordered bounded history → interpolation → renderer
input intent  → command encoder / session transport → authoritative zone
```

`web/src/replication.ts` decodes visible projections through `mmorpg-wasm` (the Rust `mmorpg_protocol` decoder, with TypeScript types generated by `tsify`, #541). The history and interpolation are `mmorpg-client-model`'s `SnapshotHistory` (#1058, Atlas 6.1.i1058), which both clients share: a 32-snapshot history that rejects duplicate/out-of-order samples, draws units 2 ticks behind the newest projection (closing the gap while projections stall, so the latest pose holds during packet loss), interpolates positions and shorter-arc facing between known ticks with one walk over the two bracketing projections, and changes new/despawned entities at sample ticks. Long gaps and zone, content or viewer changes start a new stream; a transport adapter also resets on reconnect or authority-epoch changes. The browser's `mmorpg-wasm` `UnitPresenter` keeps the history of the projections it is pushed and samples it itself; the native client samples it directly.

The demo feeds this history through a `WorldSource` (`web/src/world/`): an asynchronous `join` that resolves with the first projection, `leave`, `sendCommand` (returning the sequence the intent goes out under, so windows can tell when the zone answered their own intent), `advance(dt)` (returning the projections received since the last call), `latestProjection`, `shown` (how far the frame lags the newest projection for the presenter's interpolation, the predicted own body while the source predicts, or a scrubbed recording's exact units) and `linkState`. `LocalZoneSource` wraps the `mmorpg-wasm` `LocalZone` ([ADR 0002](adr/0002-browser-embeds-zone-simulation.md)): it joins with the character's class and sex (the class choice is the player's sequence 1), encodes command wire v9 with strictly increasing sequences, runs fixed 60 Hz ticks from a bounded accumulator (at most four catch-up ticks per frame), and decodes every tick's encoded player-scoped projection. `OnlineZoneSource` reaches a zone host over WebTransport instead: `web/src/session/` implements the `game-server` welcome, command and snapshot frames, fragment reassembly and command sequencing (discrete intents are resent until acknowledged and never overtaken), and the source joins with the same class choice, validates zone, viewer and content revision, samples remote bodies two ticks behind the newest projection like the native client, and resumes once after an interruption. Presentation never sees canonical state, the simulation or the transport, so both sources are interchangeable. The browser owns no movement, collision or interaction rules; input becomes intent through an outbox that mirrors the native client's resend rules.

Static scenery comes from the module's `scenery()` export behind a `SceneryProvider`. The export maps `mmorpg-scenery`'s Greyhaven Vale into format `mmorpg.scenery`: the terrain grid every 4 m over ±200 m and a far ring of the same relief every 20 m over ±600 m, each with one biome ID per sample; a prop kind table and one compact record per prop (`[kind, x, feetY, z, yaw, scalePermille, halfX, halfY, halfZ]`, feet standing on the relief); every structure's exact core collider box; road centre lines; the lake as water; and the core's named areas. The TypeScript decoder fails closed on unknown kinds and malformed records. Area lookup and relief (`Scenery::height_at`) call back into Rust. The page refuses scenery whose content revision differs from the zone's. The export also carries a hash of its complete presentation data, at the actual exported terrain resolutions, as `presentationFingerprint`, included in browser resource keys independently of gameplay revision. The saved Outpost grass family is compiled from asset-tooling-filtered placements; [the authoring workflow](SCATTER_AUTHORING.md) preserves accepted IDs and excludes detail without modifying core content.

The world presentation (`web/src/world/world-view.ts`) builds the static scene once per content revision and then only moves transforms:

- **Static world (shared, #184).** `mmorpg-presentation` builds the terrain, roads, water and every prop model once in Rust, and both clients draw exactly those draws: the native client lowers them to wgpu meshes (`crates/mmorpg-client/src/world.rs`), and the browser decodes them from `mmorpg-wasm`'s `staticScene()` export (format `mmorpg.static-scene`, bulk positions, normals, colours, indices and model matrices as typed arrays) in `web/src/world/scenery-nodes.ts`. Terrain is vertex coloured with smooth normals; roads, the plaza, the field and the lake shore are smooth surfaces over the grid. Props get low-poly models per kind built in the prop's frame around its body box, so a structure's walls stand on its placement box (a test keeps walls at body height on it); its collision is generated from those drawn parts ([static collision](STATIC_COLLISION.md), #683), and they stand on the drawn terrain rather than on their exported feet height. Parts merge into one mesh per (spatial chunk, colour, cull class); repeated vegetation and rocks share instance geometry. Trees, bushes (#596) and rocks (except climbing rock) are asset-tooling's `greyhaven-nature` bundle (#49, `mmorpg_presentation::nature`): both clients place its entries where the procedural model stood and pick each one's level of detail with the shared `nature::Lods` (cross-faded switches); their procedural models are `Kit::Nature` fallback groups, drawn only until the browser loads the bundle. The ladders, climbable ropes and climbing ivy are the climbing kit (#621, `mmorpg_presentation::climbing`), drawn the same way over `Kit::Climbing` fallbacks. The highland crags wear the crag kit's rock modules (#668, `mmorpg_presentation::crag`), laid out by its layout rule over `Kit::Crag` fallbacks; the boxes stay the colliders. The kit's outcrops stand where the world dressing places them (#683, `mmorpg_presentation::world_dressing`), over collision generated from their art; their plain collision surface is the `Kit::Crag` stand-in. Loose rocks collide as the bundle's convex proxies (`mmorpg_core::RockShape`) fitted into their boxes. Grass, flowers and small props hide beyond 75–150 m. Windmill sails, the campfire flame and reeds are animated parts whose matrices `staticSceneMotion` computes per frame. Resource keys carry the scene prefix `scenery:<content revision>:<geometry hash>`. Generator behaviour is tested in `crates/mmorpg-presentation/tests`; the native world-frame parity test checks that the browser's decoded nodes equal the native draws.
- **Units (shared, #184).** `mmorpg-presentation::units` presents every unit for both clients: imported players, residents and wildlife when their models are ready, plus procedural units without imported art fitted to their collision boxes, locomotion and action poses for every actor's own attacks, casts and releases, spell visuals, confirmed-hit impacts, the directed-strike sweep, the viewer's guard and block flashes, target rings and witnessed death falls (health shows in each client's screen-space nameplates, #1651). It also picks each imported model (asset-tooling's Ranger for players, the Quaternius CC0 animals, Atlas 6.3.6/6.3.7) and its clip and clip time. The native client loads imported models with `gltf` and skins them on the GPU; the browser pushes each received projection into `mmorpg-wasm`'s `UnitPresenter` and per frame gets its draws plus the imported models to pose with three.js (`web/src/world/unit-presenter.ts`, `units/quaternius-units.ts`). Picking uses the submitted geometry and the posed skinned meshes.
- **Sky and camera**: the canvas is transparent over a CSS gradient sky that tracks the horizon line, with slowly drifting clouds and a subtle time-of-day drift; reduced motion stops every cosmetic animation. The orbit camera eases its zoom, stays above the rendered ground under it and collides with nothing else; a left drag orbits freely and a right drag turns the character.
- **HUD**: a circular minimap painted from a map image rendered from scenery (in the browser, #527: a small 1 px/m map around the player from the first frame, then the whole 2 px/m map painted in a dedicated worker and handed over as a transferred bitmap; where workers fail the page builds it from idle time, and a finished map is kept for re-entering the world), and an F3 overlay with frame rate, node counts and the renderer's work observations. `?debug` adds camera viewpoints and statistics for browser acceptance; they never touch the simulation. In development builds (the Vite dev server, a debug native build) F4 toggles the body overlay (#39): the shared unit presenter draws each unit's authoritative collision body, the upright capsule of a player, creature or minion or a resident's fixed box, translucent over its presented model, so a gross mismatch between the humanoid and the body is visible. In any build, the browser's local zone draws its own hit geometry with `?hitboxes` (or F10 under `?debug`, #1311): `ZoneSimulation::hitbox_debug` reads what the hit tests read, each unit's hurt volumes (#1539: its head, torso and limb capsules, posed and turned to its facing; players cyan, creatures green) over its faint movement box, each winding basic strike's slash (#1315: the weapon's swept segments, aimed at the nearest unit ahead, the frames its blade has passed bright and the rest of the cut dim, #1603; a jumping strike's landing sector) (yellow, red once it resolves) and each creature's attack reach to its target, its front half, with the ball of its striking part at the attack's contact pose (grey, orange while an attack winds, red at contact). It is read-only and only the local host has it; an online client has no authoritative zone.
- **Frame stages (#1060).** `WorldView.frame()` runs one presenter per stage over one reused frame context, in the order of `WORLD_FRAME_STAGES` (`web/src/world/frame-stages.ts`): input, replication, units, camera, scenery, render, HUD and panels. Every received projection reaches the panels during replication; the panels stage redraws bags, the character pane and loot from the latest projection only when it or the shared bag state changed. The render roots live in a registry that each root owner (unit models, kits, buildings, animals, ground, grass, effects) feeds through a roots revision, so a frame whose roots did not change reads one number per owner and builds no list (`world-frame` in `.performance/contract.json`).

Combat input and feedback are small modules under `web/src/world/units/` hooked into the world view. Tab or a right click (a right drag still turns; a tap on touch) selects, the left mouse button or gamepad X swings where the character faces (#517), 1–4 use the class's abilities (offensive ones fire where the character faces, heals and buffs at the selected friend or yourself) (`web/src/world/units/abilities.ts`), Escape cancels a cast and R releases a dead spirit; each is an intent resolved against the latest projection when the next frame sends it. Two HUD text lines show the viewer's health, resource, cast progress, combat state and target (with its cast) and the latest feedback event. Names come from the module's versioned `catalog()` export (`mmorpg.catalog`: creature templates with family, behaviour, levels and body size, NPCs with roles, area names, immutable item names/stack limits, classes and abilities), which carries the content revision; the browser refuses to enter a zone whose revision differs from the catalog's. Combat numbers, spawn points and AI never leave Rust. The class HUD (`web/src/world/units/class-hud.ts`) adds the action bar, player and target frames, cast bars and combat text; overhead nameplates are a pooled DOM layer over both renderers (`web/src/world/units/nameplates.ts`) placed by the shared `mmorpg_client_model::nameplates` rules (#1651).

Both hosted clients predict the own body over the validated zone content using `mmorpg-core`’s movement and physics and `mmorpg-client-model`’s acknowledgement-based replay (#1508). Prediction affects the local pose and camera. Combat, the latest observed tick and remote entities continue to come from the authoritative projections. An interrupted or changed connection retires the old prediction and starts with its new authoritative projection.

Authored assets need an immutable manifest connecting render assets and server collision content to the same revision, with coordinate/scale compatibility checks. Asset streaming, LOD, animation and effects stay client-owned. Missing or incompatible content should stop entry into the zone rather than silently render a different physical world.

## Rendering and asset provider adoption

This is a **source-backed integration snapshot**, not a second product decision or a
claim of visual production readiness. Dependency manifests and actual call sites
determine current usage; [3D Lab](https://github.com/moritzbrantner/3d-lab)
owns its reusable rendering contracts, while this repository owns whether a
capability is adopted in the playable game.

| Capability | Actual provider and role | Evidence and remaining gap |
| --- | --- | --- |
| Browser scene rendering | **Active:** Three.js `0.187.0` through branch-followed `@moritzbrantner/three-d-renderer` (a Three.js adapter, not a separate GPU engine). | [Web dependencies](../web/package.json), [renderer creation](../web/src/main.ts), [game presentation](../web/src/world/world-view.ts). The ordinary scene works; this is not evidence of game-ready rigged humanoids. |
| Browser scene rendering on WebGPU | **Opt-in, not the default** (`?renderer=auto` or `webgpu`, #1382): the native client's presentation on render-engine's browser adapter, through `mmorpg-webgpu`, chosen by render-engine's `selectBackend` with the Three.js client as the automatic fallback. | [ADR 0019](adr/0019-browser-webgpu-backend.md), [page world](../crates/mmorpg-client/src/graphics/page.rs), [backend selection](../web/src/render-backend.ts), [session](../web/src/graphics-session.ts). Greyhaven only; loads its art whole, costs about twice the Three.js client's main-thread frame time and is verified in Chromium on Linux alone ([gaps](BROWSER_CLIENT.md#graphics-backends)). |
| Native scene rendering | **Active:** `wgpu`/`winit` with branch-followed [render-engine](https://github.com/moritzbrantner/render-engine) (Bevy-oracle lighting, #529); 3D Lab `three-d-core` and `three-d-camera` stay the CPU geometry and camera, **not** the browser renderer. | [Native dependencies](../crates/mmorpg-client/Cargo.toml), [GPU implementation](../crates/mmorpg-client/src/graphics.rs), [native smoke](NATIVE_CLIENT.md). The native renderer skins imported figures on the GPU. |
| Character appearance and motion | **Active but provisional:** [game-owned procedural poses](../crates/mmorpg-presentation/src/units/animation.rs), [model selection](../crates/mmorpg-presentation/src/units/mod.rs), and [imported character art](AVATAR_ASSETS.md). | Both clients pose the same imported figures and procedural creatures. [Avatar assets](AVATAR_ASSETS.md). |
| Offline asset processing | **Used for bounded authoring:** asset-tooling recipes produce saved [grass](SCATTER_AUTHORING.md) and [relief](RELIEF_AUTHORING.md) inputs; runtime scenery still belongs to `mmorpg-scenery`. | These recipes are not a complete approved humanoid or environment bundle. Source selection and promotion belong to [Asset Tooling #108](https://github.com/moritzbrantner/asset-tooling/issues/108), [#109](https://github.com/moritzbrantner/asset-tooling/issues/109) and [#118](https://github.com/moritzbrantner/asset-tooling/issues/118). |
| Skinned GLB and named-clip rendering | **Available in 3D Lab; not adopted here.** The [revision MMORPG pinned when this was recorded](https://github.com/moritzbrantner/3d-lab/blob/df52c324a5692d04d2016d8a29f5bc4368e4aac0/package.json) exports `./imported-character`; the playable game does not consume it. | [3D Lab #87](https://github.com/moritzbrantner/3d-lab/issues/87) validated a real skinned **Fox fixture**, not an approved MMORPG humanoid. Consumer uptake, clip-state mapping, game-camera appearance, multiple poses, and browser smoke are unproved here and belong to [#51](https://github.com/moenarch-games/mmorpg/issues/51). |
| Direct Three.js imported-character path | **External reference, not a game integration.** [3D Lab's Chromium comparison](https://github.com/moritzbrantner/3d-lab/blob/main/docs/specs/imported-character-acceptance.md) uses `GLTFLoader`, `SkinnedMesh` and `AnimationMixer` as independent reference behavior. | Before replacing or bypassing the pinned renderer, compare the same approved humanoid and clips through both paths. A new consumer implementation needs an explicit repository-local ownership decision, not a silent second renderer. |

**Provider policy (owner clarification, 2026-10-17; Atlas 6.3.5):** use mature external rendering and asset-import implementations while internal tools have not demonstrated equivalent capability on the actual game. Working internal mesh/camera contracts may remain; a missing internal capability does not automatically justify an upstream prerequisite. Keep one provider per capability and establish consumer acceptance before adoption. The ownership map above records current integration, rather than requiring internal tools to be completed first.

**Adoption gate:** demonstrate one license-approved, deforming humanoid in the real
Greyhaven browser game at gameplay camera size, with accepted locomotion/clip
transitions, shared immutable assets across multiple characters, and focused
browser evidence. Compare visual quality, correctness and resource cost to the
external reference. Preserve server-authoritative placement, combat and physics.
Native parity is independently tracked; no browser acceptance silently proves
it. An accepted 3D Lab fixture or newer source revision is *not* evidence that
this MMORPG consumer has adopted it.

Keep this status with the affected implementation change; cite the actual
manifest, import or call site and executable evidence. Do not create another
manually synchronized dependency registry or expand the [Decision Atlas](https://github.com/moenarch-games/mmorpg/pull/150)
with transient implementation status. Existing presentation [#27](https://github.com/moenarch-games/mmorpg/issues/27),
humanoid [#39](https://github.com/moenarch-games/mmorpg/issues/39), and first-skinned-character
[#51](https://github.com/moenarch-games/mmorpg/issues/51) issues own delivery.

## Handoff transaction

A transfer ID is independent of connection and session identity. The metadata registry permits one unfinished transfer per entity and binds its source and destination grants by authority identity. Renewal is safe; stale epochs and transfer-ID collisions fail closed. Committing a transfer releases the entity's reservation, and retrying an old commit cannot release a newer reservation.

Character transfers (#145, [ADR 0007](adr/0007-seam-corridors-and-character-transfer.md)) follow this ordering, in `mmorpg_game_server::handoff`:

1. The source freezes the player at a tick boundary and exports the `CharacterTransfer`; the character store records it as the pending handoff under the source's character lease (from then on nobody writes, releases or acquires the character); the registry prepares the transfer.
2. The destination stages the payload idempotently. A staged character does not tick or accept commands.
3. The destination records its acceptance: the decision point. Before it the source may abort (`HandoffPhase::Aborted`) and stays authoritative; from it on the transfer completes. The store then commits the transfer's record and grants the destination the lease in one step.
4. The source retires its frozen copy and commits the transfer.
5. The destination activates exactly once. Part 3 issues the new session route.

Every step is idempotent per transfer ID. Recovery reconciles the source's frozen copy from the handoff record, a resent offer completes the destination's staged one, and a character whose hosts both stopped is resolved from the store's pending copy by whoever next acquires it: an accepted transfer completes to its destination, an unaccepted one is taken back only by a newer epoch of the source zone. Hosts carry transfers over an unauthenticated TCP link (`transfer_link`) that must run on a private network only; the destination stages the store's pending copy, the one the source committed under its lease, and refuses an offer that differs from it (#1143), so the link carries no authority over the character. Handoff hosts keep the registry in PostgreSQL (`PostgresHandoffs`, checked against the zone grants in one transaction); the in-memory reference model implements the same `HandoffAuthority`. Retention of terminal records remains open.

## Party membership

Parties (#404) are cross-zone, so membership has one owner outside any zone: the fenced party directory (`mmorpg_control_plane::party`, shared PostgreSQL store for trusted-LAN handoff hosts, in-process elsewhere). Zones hold only each player's versioned view as canonical state, set by a trusted host input, and share kill XP, kill credit and corpse eligibility from those views; the directory never touches gameplay. See [ADR 0008](adr/0008-party-directory.md).

The zone's ordinary PvE encounter classifier (#1513) starts at a first-damage tap and follows live threat and effect links to a bounded component. It verifies the current party views and returns confirmed-only eligibility for contested fights, public encounters, PvP, world interference, and unavailable participants. The hosted projection also checks runtime connection state, including reconnect grace. A derived index shares creature edges across viewers of unchanged state. The fenced zone host owns rewards and execution. The claim is a read-only input for future party prediction.

## Logical-zone partitioning

`mmorpg-control-plane::LogicalZone` is the in-memory reference contract for distributing one busy logical zone over several hosts (#146, Atlas 1.1.2 and 1.3). It decides only which partition owns which entity; the zone reports entity columns and interaction edges and keeps every gameplay outcome.

- **Identity.** Zone ID, content revision and the simulation timeline belong to the logical zone and never change with the layout. Command sequence numbers are tracked per logical zone, so an entity that migrates keeps its identity and stale or duplicate sequences still fail closed.
- **Layout.** Partitions are contiguous column strips, one per distinct live host. Every layout change advances a layout epoch; `PartitionRef` tokens from an older layout fail closed. `repartition` rebalances by load; dropping hosts merges strips and adding hosts splits them.
- **Interaction islands.** A cut never falls inside a connected island. When new interactions straddle a cut, the cut moves to the nearest valid column; if none exists, the two strips coalesce and the left host keeps them. An island larger than a host's capacity stays on one machine and is reported as a capacity condition. Neighbours may read entities within a margin as ghosts, but `authorize_mutation` admits only the owner.
- **Tick barrier and overload.** Every partition reports tick N before tick N+1 starts, and topology changes wait for the barrier. Each tick advances simulation time by exactly the fixed timestep; the barrier takes as long as the slowest partition, so overload slows the whole zone (time dilation) instead of lengthening the timestep.
- **Clock domains.** `ZoneTimer` declares its domain: gameplay timers use `SimulationTick` and slow with the zone; real-world commitments use a caller-supplied `RealWorldInstant`.

The model does not host partition-local simulations or move entity state between machines.

## Persistence and operations

### Durable characters (#30)

`mmorpg-core` defines `CharacterId` and the versioned `CharacterRecord`: class, level, XP, money, bags, equipment, quests, health, class resource, running cooldowns and location. `ZoneSimulation::capture_character` and `admit_character` convert between a live session player and the record deterministically; session and tick-local state (held input, intents, events, chat, target, casts, auras, guard, zone-local inventory revision) is not durable and starts fresh. `mmorpg-protocol` encodes the record strictly (`CHARACTER_RECORD_WIRE_VERSION` 1 and `CHARACTER_RECORD_SCHEMA_VERSION`, a random token per ADR 0006); the decoder also reads every earlier schema it lists, filling the fields that schema lacked with starting values, and rejects any other schema.

`mmorpg-characters` owns the offline record and the exclusive live lease. A zone acquires a character as `LeaseHolder { zone_id, zone_epoch }`; any other zone or a not-newer epoch is refused while it is held, and only a newer epoch of the same zone (whose older host the control plane already fenced) may supersede it. Each acquisition has a fresh generation; commit and release require the current one, so a superseded or released holder fails closed without writing. Once an epoch held a character, older epochs of that zone can never acquire it again. Committed reads answer from the store alone, never from the holding zone. The rules run once over an `EntryBackend` that only provides an atomic read-modify-write of one entry: `FileEntries` (per-character OS file lock, synced temporary file and atomic rename) for development and LAN hosts, the Pages host's `localStorage`, and `PostgresEntries` (feature `postgres`) for production: one `bytea` row per character in the `mmorpg_characters` schema, updated in a transaction under a per-character advisory lock, with statement/lock timeouts, a cancel token, versioned migrations (`crates/mmorpg-characters/migrations`, applied by `postgres::migrate`) and a `mmorpg_characters_store` access role; hosts refuse a schema of another version. Corrupt, truncated, mismatched or other-version entries fail closed.

Zone hosts admit a leased record through trusted, replayed host inputs (`character_admission.rs`), so it enters the replayed simulation in order with commands; the unauthenticated `CharacterId` claim of Atlas 3.1.5 is how development/LAN, persistence and handoff hosts reach it. Because claims are unauthenticated, hosts listen on loopback unless configured otherwise, and a zone bounds and times out sessions that have not claimed (#1141, [bind address and claims](NATIVE_CLIENT.md#zone-host-modes)). The persistence host commits reward receipts with the character record that holds them, at logout, handoff, snapshot, (`events`) at once or (`selective`, the default) when recovery applies the local log that logged them at once (TECH-005, ADR 0023); reward capacity defers zone payouts instead of aborting a tick (#1112) and incident receipts expire (#1128), see [the protocol](PROTOCOL.md#reward-capacity-never-aborts-a-tick-1112).

Keep the zone hot loop independent of durable I/O. Send bounded checkpoint and durable-command work to an explicit persistence adapter with deadlines and backpressure. Store the zone epoch with every write and condition writes on current authority. Character/inventory/economy transactions belong at durable command/query interfaces; event sourcing remains optional.

A host without a database stores its zones every second beside `game-server`'s recovery bundle, as a baseline at most about ten seconds old and the inputs accepted after it, and starts from the newest file that loads ([ADR 0026](adr/0026-stored-baselines-without-a-database.md)). The bundle alone protects graceful restarts of the exact hosted zone set. Neither provides identity authentication or lease authority. Recovery must acquire fresh authority before resuming or publishing.

Status endpoints are operational projections only. Fleet readiness must eventually include a valid permit, compatible content, recovered state and admission capacity. Drain should stop admission first, settle handoffs and persistence, then relinquish authority. A health check must not grant ownership.

Bound players, physics work, pending commands, snapshot bytes and handoff queues independently. The 512-player bound is not a measured capacity claim. Measure deterministic named workloads (sparse travel, dense hub, collision-heavy encounter, reconnect burst, handoff retry storm) before changing limits or adding spatial partitioning. A crowded encounter remains one authoritative physics island unless gameplay explicitly permits an instance/zone split.

## Deployment acceptance gates

Before enabling a distributed fleet, prove with failure injection:

- old-host isolation, lease expiry and reassignment cannot produce accepted stale writes or snapshots;
- pauses and restart cannot extend authority by resetting local time;
- crash at every handoff phase neither duplicates nor loses the durable character;
- checkpoint/content mismatch fails closed and recovery continuation remains deterministic;
- unauthenticated sessions cannot select another account's character;
- overload and drain preserve authority while bounding queues and work.

The current tests prove reference fencing, handoff metadata safety, real engine collision and physical continuation, wire compatibility, client interpolation, and two native clients sharing authority over real loopback WebTransport. The explicit native smoke harness checks GPU readback and optionally a real window. The existing transport still sends whole snapshots as datagrams: dense projections that exceed the negotiated packet budget fail closed. Bounded chunking/replication must be solved in `game-server` before claiming crowded-zone networking capacity. These checks do not claim those production deployment gates are complete.

## Review provenance

This architecture revision was reviewed from repository baseline `3abb86fbd50179487f51ab10e3f88ec585b5a53f`. The live shared conventions resolved to sourceRevision `e6acb5310afaf15c0cba24f87108f5f4ad1bedc3`; this records review provenance, not a consumer policy pin. Validation used Rust 1.98.0 and Bun 1.4.2 with committed dependency locks. The workspace format, Clippy, test and build gates passed, as did client contract tests, type checking, production build and a Chromium movement smoke check.

Starter progression is core-owned: death rewards the eligible tapper exactly
once; XP/level are character-durable canonical facts and exact self-projection
state. Leaving clears taps so a reused session-local player ID cannot inherit
an old reward. Shared rules and cap behavior are in PROGRESSION.md.


The browser Bags panel reads only the self sheet. It caches the last received
slots across omitted sheets, disables intent while a higher revision is missing,
and an online session's decoder keeps every sheet until its successor arrives (#544). Its session identity and tick/revision
checks reject stale updates; enter/leave clears selection, slots and feedback.
The panel sends `MoveItem` through `WorldView` and the existing sequenced source,
without simulating moves or grants. A bounded source advance returns each decoded
projection in tick order (at most four local catch-up ticks), so intermediate
sheets and refusals reach the bag cache before drawing the newest frame. The catalog export
(creature, NPC and area names, items with their slots, stats and sale values, classes and
abilities, vendor stock and quests)
carries no version: the same build produces and reads it, and its strict decoder rejects another
shape ([ADR 0006](adr/0006-merge-safe-format-identities.md)). Wire compatibility is the derived
protocol ID ([ADR 0012](adr/0012-derived-protocol-id.md)) and content identity the content hash;
only content identity changes scenery metadata. Quest rules, the log and markers are core's (`mmorpg_core::quest`, tick steps 1 and 8); see [STARTER_ZONE.md](STARTER_ZONE.md#quests).

Corpse reward authority lives in `mmorpg-core`'s `corpse_loot` module. Immutable
bound content owns reward rules; a domain-separated canonical RNG generates
once per death. Tick-time claims validate owner, death fence, expiry, player life
and 3D reach, then atomically settle money and items before consuming rewards.
Projections repeat copper and complete optional loot state; bag state retains its
existing change/periodic resend policy. Adapters only carry sequenced commands
and bounded projections. See [LOOT.md](LOOT.md). The browser Loot panel reads the received sheet and copper, rechecks queued claims through `LootState`, and selects owned corpses through existing target intents. Every intermediate source projection reaches both economy caches before the newest frame is drawn. Opening Bags closes Loot and vice versa; leave/reset clears both.

## Durable empty-zone lifecycle

The PostgreSQL/S3 host implements bounded empty residence, verified checkpoint suspension and cold direct-route admission through the shared runtime hooks. Default resume freezes all authoritative time; optional subsystem transitions require explicit input and remain opt-in. See [the implementation and scope](ZONE_LIFECYCLE.md) and [ADR 0004](adr/0004-durable-zone-suspension.md).

### Authored static collision (#639)

[Static collision authoring](STATIC_COLLISION.md) describes immutable indexed triangle
meshes loaded by `ZoneDefinition`, independent of visual terrain tiles and LOD.
Redbrand's public outer cave demonstrates a terrace entrance, solid shell, authored
floor and stacked walkable shelf. Physics Engine owns character/query and rigid
debris/movable-prop contacts against authored static meshes and convex rocks
(Atlas 2.1.i647). Isolated rigid response worlds retain static geometry and transfer
canonical pieces in and out each tick. Recovery reconstructs geometry and physical
state from the canonical game snapshot. Rapier and backend selectors are compiled
only by the optional `physics-ab` diagnostic feature. See [physics backends](PHYSICS_AB.md).
