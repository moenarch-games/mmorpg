# Run the native multiplayer slice

The native client is a Rust executable using wgpu and winit. It connects to the existing zone host over TLS/WebTransport. It renders Greyhaven Vale from `mmorpg-scenery`: biome terrain, roads, shoreline, water, vegetation and the same procedural prop categories as the browser. Interpolated snapshots supply players, creatures and NPCs. Position and collision outcomes come from the server; units are drawn at their physics position plus shared presentation relief.

Native rendering draws the retained mesh, transform and material draw frames with [render-engine](https://github.com/moritzbrantner/render-engine) (#529), followed by its `main` branch and measured against Bevy in its own repository. Static scenery and props are uploaded once into its `World`, and a frame shares them as `DrawBatch`es that the renderer resolves into instances once and reuses until the batch is dropped (#588); a drawn batch and each drawn tree or rock level are render-engine retained instances (#728), added when first drawn and removed when no longer drawn, so a steady frame writes no scenery instances; only the per-frame draws (units, effects, animated props, door swings) are resolved each frame. Skinned units are skinned on the GPU (#595): each imported model's primitives are uploaded once in their bind pose with joints and weights and shared by every unit of that model, each unit has one render-engine skin, and a frame uploads only its joint palette. A unit is posed once a frame and its held items, plates, hair, head label and channel hand read that pose; a quantized mesh's bind shape (its dequantizing scale and offset, which its skin carries in every inverse bind matrix) is folded into its bind-pose vertices at load, so a figure's palette holds one slot per joint and bind pose (65 to 133) instead of a copy of the rig per mesh (845, #1421). The zone's clock gives the hour: render-engine's `DayCycle` places the sun (cascaded shadows) and the moon, its physically based sky follows them and lights the scene through its filtered environment light, and the frame is exposed by sun elevation and tone mapped (Tony McMapface). Distance fog keeps the browser's palette. Campfires, lamp posts and the market's lantern post are point lights (`mmorpg_presentation::lights`), and flames, lamp glass and lit windows glow. The egui interface is drawn over the tone-mapped frame. The browser lights the same way through render-engine's three.js port `@moritzbrantner/three-lighting` (#600, `web/src/world/lighting.ts`): the same `DayCycle` sun and moon, atmosphere sky and its environment light, exposure, tone mapping, fog and point lights, with three sun cascades instead of four over the same 160 m (three.js redraws the scene per cascade). To cut that cost (#1083) the two far cascades take turns, each redrawn every other frame and otherwise kept with its matrices, so no shadows swim. Casters smaller than 2 texels of a cascade cast nothing in it. Units cast through skinned proxies that meshoptimizer simplified to about 30 % of their triangles in the near cascade and 10 % farther out (`web/src/world/shadow-lod.ts`), in a worker once per look (#1122, `shadow-bake.ts`); a new unit casts its full proxy until its levels arrive. Kit trees, rocks and bushes cast with a coarser level in each farther cascade, and brook turf casts only into the nearest cascade. Only where the browser lacks `OES_texture_float_linear` or `EXT_color_buffer_float`, and on the character-selection stage, the CSS sky shows through a transparent canvas, lit by one directional light and an ambient sky term tuned to the native frames. Both clients take the sun path, exposure curve, moonlight, ground bounce, aerial perspective and the fallback sky terms from `mmorpg_presentation::lighting`, and the sky's hour and night from `mmorpg_presentation::clock` (#1059); each keeps only its renderer binding. The cosmetic day/night cycle has no authority over simulation. Ranger geometry comes from the authored OBJ package through external `tobj`; existing `3d-lab` mesh/math contracts (geometry, the CPU camera and picking) remain, without making new internal tooling a prerequisite.

Default lighting numbers (`crates/mmorpg-client/src/graphics/frame.rs`): sun 130 000 lx above the atmosphere (render-engine's `RAW_SUNLIGHT`, dimmed and reddened by the sky), 60° at noon, rising at 06:00 and setting at 18:00; moon 2 lx, opposite the sun; EV100 15 at a 60° sun, 13.8 at 15°, 11 at 2°, 6 at −4° and 2 at −12° or below; sky environment light at intensity 0.65 in daylight, returning smoothly to 0.9 at/below the horizon (no separate ambient); fully adapted cave interiors retain intensity 0.1; four sun cascades from 0.2 m, the first to 12 m, out to 160 m, none below −3°, with the browser's shadow cost controls (#1335, `graphics/shadow.rs`): a caster under 2 texels of a cascade casts nothing there, the three far cascades are redrawn every other frame, instanced detail (ground cover, handholds, repeated prop pieces) and breakable pieces cast only into the two near cascades and brook turf only into the nearest, and skinned units cast meshoptimizer-simplified proxies of their bind pose (about a third of the triangles in the near cascade, a tenth farther out), which the camera and the water's reflections also draw where their error stays under a quarter pixel (from about 47 m and 186 m for a body at 1080p, #1709); a figure dressed from the garment library instead draws its body and garments at one authored level of detail (asset-tooling #995, #1735), picked from the body's `lodChain` (its bounding sphere's projected size against each level's `minScreenSize` times the preset's LOD bias; low never draws lod0) in the camera and the reflections alike, and casts lod2 into the near cascade and its coarsest level farther out; a piece without levels draws and casts as before; trees, bushes and rocks the camera draws at their full level cast their first level into the two far cascades, leaf cards and all (#1709), and the Sunken Shrine's cave past its first cells is drawn only while the eye is in it or at Stillwater (`mmorpg_presentation::enclosed`); emissive colours at 80 cd/m²; campfires 1 800 lm (range 16 m, flickering), lamps 900 lm (range 12 m), unshadowed, assigned to view-space clusters so a fragment shades only its cluster's lights (render-engine's default since render-engine#94, #725; the per-fragment loop where the device lacks the storage buffers); aerial perspective as atmospheric fog (#526): contrast falls to 5 % at 6 km, extinction weighted 1.1/1/0.9 and inscattering 0.9/1/1.1 per red/green/blue, so distant ranges turn blue but keep their shading.

**GPU particles** (#769, Atlas 6.3.i769) use render-engine's emitters in the same `World` and frame (`crates/mmorpg-client/src/graphics/particles.rs`); render-engine simulates and draws them, the client only decides where and when. Every Greyhaven campfire (the flickering campfire point lights, embers 0.45 m below) gets additive flame licks, sparks streaking along their velocity and lit, fogged, soft-edged smoke; every still water body (Stillwater Lake and the marsh pools) gets a few faint, lit mist wisps lying on its surface, separate from the distance fog: wide, low sheets three tenths as tall as they are wide, so the lit fragments stay near the water (#1781: at `stillwater-shore`, 1920×1080 high, the `particles` pass fell from 1.96 to 0.81 ms GPU). A zone-confirmed hit (`DamageDealt`, `DamageTaken`, `DamageObserved`) or block (`Blocked`) bursts the browser's authored asset-tooling puff or ring sequence (#52, `web/public/effects`) at the struck unit's presented body centre, with smaller copies thrown along the blow from the striker; the trimmed atlas frames are repacked once into a flipbook that keeps the authored per-frame timing. Each projection's impacts are admitted once, when the presentation accepts it as newer, and are dropped when the struck unit is not presented; a striker the viewer cannot see only loses the direction. The soft sprite and the four impact flipbooks are uploaded once per renderer; environment emitters live as long as their scene and are replaced, never accumulated, when the scenery changes; the six impact emitters spawn only by bursts and are bounded by their capacity (32 sequences per kind and intensity). Particles step at a fixed 60 Hz on the client's presentation clock (at most three steps per frame), never zone state. Reduced motion retires the campfire and mist emitters and plays impacts with the authored subtle sequences in place, without the spray. Exclusions: no precipitation or weather (the scenery and zone have no weather data, and none is invented), no particle editor, browser WebGPU particles, trails or collisions; the browser's #52 sprites are unchanged and particles never feed back into gameplay, combat timing or the network.

Particle evidence: `MMORPG_PARTICLE_SHOTS=<dir> cargo test --release -p mmorpg-client --lib greyhaven_particle_shots -- --ignored --nocapture` writes a campfire by day and night after five seconds of GPU simulation (fast-forwarded without redrawing the scene, and checked against a frame without particles), mist on Stillwater Lake and hit and block bursts from a gameplay camera; `cargo test --release -p mmorpg-client --lib greyhaven_particle_lifetime -- --ignored --nocapture` checks camera movement, emitter replacement on a new scene, repeated bursts staying within capacity and dying out, and reduced motion. `outpost_frame_time` (below) reports the CPU particle step and, with GPU timestamps, the `particle_sim` and `particles` passes; `MMORPG_PROFILE_NO_PARTICLES=1` disables the particles for an A/B and `MMORPG_PROFILE_FRAMES=<n>` (at least 8) shortens the default 240 frames per view. On an RTX 3060 Ti at 1280×720 the hub view measured a 5.91 ms median GPU frame with particles (`particle_sim` 0.02 ms, `particles` 0.05 ms) against 5.83 ms without (advisory, not a gate).

Lighting evidence: `MMORPG_LIGHTING_SHOTS=<dir> cargo test --release -p mmorpg-client --lib greyhaven_lighting_shots -- --ignored` writes the Outpost at noon, dusk and night and a campfire and the lantern post by night; `cargo test --release -p mmorpg-client --lib outpost_frame_time -- --ignored --nocapture` prints the advisory frame time of six Greyhaven views: the debug viewpoints `hub`, `woods`, `vale` and `lake` (#692), `starter`, the camera a new character gets at spawn, and `crowd`, 64 players (the projection's unit cap) of every class on the hub plaza (#724), and `MMORPG_PROFILE_VIEW=<name>` times one of them, `MMORPG_PROFILE_SIZE=<width>x<height>` renders at another size than 1280×720 (#1381), `MMORPG_PROFILE_CROWD=<players>` stands fewer players in the crowd and `MMORPG_PROFILE_SHOTS=<dir>` saves each view's next frame as `frame-<view>.png`, at a fixed clock so two builds' shots match (#1421); the first line names the adapter, its backend and driver. Per view it prints the median, p95, p99, maximum and first frame of the wall time, render-engine's CPU `prepare` and `encode`, `Presentation::frame` (`presentation_ms`), the renderer's resolution of the frame's draws into instances (`instances_ms`) and the GPU time (timestamp queries, where the adapter has `TIMESTAMP_QUERY`), the median GPU time per pass, `Viewport::work()` and the `World::work()` uploads over the view, and the raw per-frame lists including the first frames. It is a manual measurement, not a gate.

The Outpost grass family uses the [saved exclusion-mask package](SCATTER_AUTHORING.md) through shared scenery, retaining accepted transforms as shared immutable geometry with instance transforms.

The Outpost terrain and presentation heights consume the [saved relief field](RELIEF_AUTHORING.md) through the same shared scenery owner. Native smoke also renders its road/plaza/building-approach camera poses; `MMORPG_SMOKE_FRAME_DIR` saves their GPU frames.

Review frames (#865): `python3 scripts/smoke-native.py --review-shots DIR` skips the host smoke and saves offscreen release frames at every fixed eye/target pose in `scripts/review-poses.json` (the browser review shots' poses, `scripts/review-shots.py`) as `DIR/<name>.png`, 1440×900; `--review-poses FILE` reads other poses. It runs the ignored `review_pose_shots` test with `MMORPG_REVIEW_SHOTS` (and `MMORPG_REVIEW_POSES`). Entity-relative and player poses are browser-only.

Creature material evidence (#1962): `MMORPG_CREATURE_SHOTS=<dir> cargo test -p mmorpg-client --lib creature_shots -- --ignored` writes the `greyhaven-monsters` creatures, the boar, the bear and a resident at her broom (#1977) at the game camera as `<dir>/<creature>/native.png`, with the recorded projections and camera beside them; `uv run --with playwright scripts/review-shots.py --gpu --renderer webgpu --combat-recordings <dir> --still` (or `webgl2`) draws the same moments in the browser.

Beast evidence (#1979): `MMORPG_BEAST_SHOTS=<dir> cargo test -p mmorpg-client --lib beast_shots -- --ignored` watches a Young Boar and a Brown Bear wander, has a Warden fight them to the death and writes every eighth tick at the game camera as `<dir>/<beast>/<tick>.png`.

Resident evidence (#1646): `MMORPG_RESIDENT_SHOTS=<dir> cargo test -p mmorpg-client --lib resident_shots -- --ignored` writes every named resident and humanoid enemy at the game camera.

## Host World

Build/install both native binaries together (`cargo build --locked -p mmorpg-client -p mmorpg-game-server`), then start `mmorpg-client` without `--class`. On the character screen, create or select a character and choose **Host World**. The game starts/reuses the sibling `mmorpg-zone-host`, waits for readiness and connects the owner through authenticated loopback WebTransport using its automatically generated certificate. The game-owned save is `<native configuration directory>/worlds/default/`: on Linux, `$XDG_CONFIG_HOME/mmorpg/worlds/default` or `~/.config/mmorpg/worlds/default`. `MMORPG_CONFIG_DIR` selects an isolated configuration directory and roster. Managed hosting serves Greyhaven (zone 1) unless the client was started with `--start isendale` (#2117): Host World then hosts Isendale (zone 2) with its own save at `worlds/isendale/`, which leaves the Greyhaven save alone and cannot be shared by invitation. The running host records its process ID in the save's `running.json`; if a host still holds the save but no longer answers (for example a hung older build), Host World names that process and asks you to stop it instead of starting a second writer (#1050).

The host registers through moenarch.com's existing lobby service once ready. **Copy invitation** appears only after successful registration, on character selection or in the Escape game menu. Sharing errors hide the invitation and offer **Retry sharing**. Local owner play continues if registration/signaling is unavailable. Invitations use the deployed [native landing page](https://moenarch.com/native.html); that page supplies instructions and public lobby metadata, not browser gameplay or proof that a host is healthy.

Guests create/select a local character, paste the complete invitation and choose **Join World**, or run:

```sh
cargo run --locked -p mmorpg-client -- --join-invite 'https://moenarch.com/native.html?lobbyId=0123456789AB&matchId=zone-1'
```

The example IDs above are illustrative; use the actual host's link. CLI joining opens character selection with the invitation filled in. The host approves the guest's displayed code in the Escape menu before that guest enters gameplay. A valid returning guest resumes their own saved character with the same local roster slot/key; select its original class. **Remove** disconnects a guest and denies further access while retaining progression. **Approve** can restore that same entitlement later. The local `guest-identities/` keys are private game credentials: retain them with the guest's configuration directory. Setup capabilities, admission tickets, TURN credentials and reconnect tokens are never stored there or copied into invitations. See [the admission decision](adr/0011-native-hosted-guest-admission.md).

The world keeps running when the client closes or crashes. **Stop World**, available on character selection and the game menu, disconnects everyone and waits for the existing final world/character save. No boot/login service or crash restart is installed. `characters/`, `recovery/` and `recovery.baselines/` remain authoritative; incompatible recovery fails with diagnostics in `host.log`, never a silent reset.

**What is saved, and starting again ([ADR 0026](adr/0026-stored-baselines-without-a-database.md)).** While the world runs, the host stores it in `recovery.baselines/` every second (every ten while nobody is there): a baseline at most about ten seconds old and the inputs accepted after it. It keeps the newest two files and the newest one known to load. Stop World also writes `recovery/`: the last baseline and the inputs accepted after it. The next start continues from there in about the same time however old the world is; after a crash or a kill it continues from the newest of those files, at most about a second back, together with its characters. If the newest saved state is damaged, the host uses the one before it and says so in `host.log`; a bundle that does not load is kept as `recovery.unloadable-<n>/`. A save written before baselines holds the world's whole history: its first start replays that once, which can take minutes for an old world (Host World keeps waiting for as long as the host answers), stores and checks a baseline, and only then removes the history.

**A world that cannot start (#1600).** When the zone host exits during startup, Host World shows its last `Error:` line from `host.log` and the log's path within moments instead of waiting at "Starting world…". If the saved world itself cannot be loaded by this build (a bundle written before per-world seeds #1111 has no `recovery.world-seed`, a content revision or protocol the build cannot replay, or a corrupt bundle), the host exits with code 76 and Host World offers **Archive this world and start a new one**. Only that click moves `recovery/`, `recovery.baselines/` and `recovery.world-seed` into `archive/<UTC time>/` in the save (for example `archive/20261205T105305Z/`) and starts a fresh world; nothing is deleted, `characters/` stays, and a running world is never archived. Pre-seed bundles are not loaded with seed 0: their manifest and image format did not change with #1111, so nothing in a bundle proves it predates seeds. To return to an archived world, stop the world and move its files back with a build that can load them. The OS-held `world.lock` spans all writers and runtime teardown; do not delete it to force another host. The private per-run certificate, key and discovery/control capability are temporary. Owner control listens only on loopback and authenticates every action. The native owner's gameplay listener also binds loopback; remote guests enter through authenticated WebRTC with direct-first ICE and configured TURN fallback.

The setup service retains its bounded lobby lifetime and renewal cap. Sharing expiry/loss clears availability; the owner can retry sharing and supply a fresh link. Expired/stopped-host links fail native admission with an actionable error; public setup metadata may remain until expiry. A transient connection interruption resumes through the existing rotating token and fenced epoch; a fresh client after host restart may wait for the prior offline character lease's normal reconnect grace. A failure before entry leaves character selection available for retry; terminal failure after connection closes the window with an explicit reopen instruction, rather than offering inactive entry controls. No guest may choose another character's durable ID. **Enter World** retains the manually configured `--url` / `--certificate` development/LAN path.

The stage-five session/lifecycle path has its own opt-in real-process check, `python3 scripts/smoke-hosted-native.py`, requiring adjacent `multiplayer-setup-service` and coturn (`turnserver`, or `MMORPG_TEST_TURNSERVER`). It uses disposable saves/guest keys and loopback setup/TURN processes; `MMORPG_TEST_SETUP_ENDPOINT` accepts only loopback HTTP for this explicit harness, never an endpoint from an invitation. Native window interaction, Windows/macOS process/key permissions and real-network MMORPG NAT/TURN remain unverified by this local check.

## Dedicated world invitations

A durable host can serve a persistent world on its own and invite native guests through the same `moenarch.com` link, guest keys and owner approval as Host World ([ADR 0013](adr/0013-dedicated-world-invitations.md), #1353). It needs the `postgres` build, PostgreSQL (migrated, with a login holding `mmorpg_zone_coordinator` and `mmorpg_zone_journal`), a checkpoint directory or S3, and an invitation directory. For one machine, the trusted-LAN storage is the simplest ([handoff hosts](#trusted-lan-handoff-hosts-145)):

```sh
MMORPG_PERSISTENCE_MODE=migrate MMORPG_MIGRATION_DATABASE_URL=postgres://postgres:…@127.0.0.1/mmorpg \
  mmorpg-zone-host
MMORPG_HANDOFF_DATABASE_URL=postgres://mmorpg_world:…@127.0.0.1/mmorpg MMORPG_HOST_ID=my-world \
  MMORPG_ZONE_IDS=1 MMORPG_CHECKPOINT_DIR=/var/lib/mmorpg/checkpoints \
  MMORPG_WORLD_INVITES=/var/lib/mmorpg/invites MMORPG_CERT_PEM=cert.pem MMORPG_KEY_PEM=key.pem \
  mmorpg-zone-host
```

The host serves zone 1 only, without `MMORPG_ZONE_ROUTES`. It registers the world with moenarch.com once the zone is ready and keeps running when every client, the owner's included, has left; stop it with `--world-owner … stop` or `SIGTERM`, which saves through the durable host's graceful shutdown. On the host's machine the owner runs:

```sh
mmorpg-zone-host --world-owner /var/lib/mmorpg/invites invite 24   # open to new guests for 24 h; prints the link
mmorpg-zone-host --world-owner /var/lib/mmorpg/invites status      # link, invitation expiry, guests and their codes
mmorpg-zone-host --world-owner /var/lib/mmorpg/invites approve 49313ca20e0f
mmorpg-zone-host --world-owner /var/lib/mmorpg/invites revoke      # refuse new guests; admitted guests keep access
mmorpg-zone-host --world-owner /var/lib/mmorpg/invites remove 49313ca20e0f  # disconnect and refuse one guest; keeps the character
```

Send the link to a friend. They paste it into **Join World** (or start `mmorpg-client --join-invite LINK`); their screen shows a 12-character guest code, which the owner approves within the minute the request waits (`deny` refuses it; `approve` after `remove` restores the same character). New guests can ask only while the invitation is open, at most 12 a minute; a closed invitation refuses them without asking the owner. Admitted guests return to their own character through any current link of the world, invitation open or not, until removed. The link changes when the host restarts or its setup lobby ends (after seven days, or when the setup service restarts); the host then registers a new one by itself, and `link` prints it. A guest whose session the lobby's end interrupted rejoins through the new link. `owner-control.json` in the invitation directory holds the owner's per-run capability (0600) and is removed when the host stops; `guest-access.json` holds the guests' public keys and character entitlements. Keep the directory with the world. To run such a world on a server with the production storage (PostgreSQL standby, S3 checkpoints), backups and crash recovery, follow [the deployment runbook](DEPLOYMENT.md).

Guests connect with WebRTC, direct first and through the setup service's TURN relay only when no direct path exists. The persistent lobby needs the setup service with persistent lobbies (multiplayer-setup-service #90) deployed at moenarch.com; an older service gives ordinary one-hour lobbies, which the host replaces as they end. `python3 scripts/smoke-dedicated-invite.py` runs the local journey (PostgreSQL 17 in Docker, a loopback setup service beside this checkout or at `MMORPG_TEST_SETUP_SERVICE_DIR`, one durable host, headless native guests): a closed invitation, the owner's session leaving, two guests in one world, revocation, removal and return after a restart through a new link with the old one refused. It runs over loopback only; play between separate networks is not covered by it.

## Optional hosted world detail

The native binary embeds essential playable content and the dog/rodent, but **does not embed the Greyhaven cat's glTF or geometry**. The cat is optional cosmetic detail with no collision, unit identity or simulation authority. Package a built game with `python3 scripts/package-native.py DESTINATION`; both binaries stay together, and the host's approved raw art is installed at `assets/ambient`. `--without-optional-art` produces an installation that genuinely lacks those external files. Source development may explicitly set `MMORPG_SHARED_ART_DIR` to the acquired ambient bundle directory; there is no automatic checkout lookup. The managed child inherits this install-path setting, while development stores/routes remain excluded.

A ready native host verifies the asset-tooling `gltf-resources-v1` manifest and the cat's immutable glTF/resource closure once, then serves only those hashes from memory over the admitted peer's optional reliable content lane. The manifest binds the core content revision and canonical bundle JSON SHA-256. A guest compares no build-time snapshot of the rolling art release (#1158): it accepts the release the host serves when the content revision matches, the bundle format is supported, the declared identity agrees with the manifest's contents and every file matches its declared SHA-256 and length, so two builds of one commit share art across a re-upload. A mismatched world revision, unsupported bundle or invalid hash never reaches the importer. No bulk bytes travel through the site or setup service. Transport admission, connection epochs, revocation and host shutdown fence the content lane alongside gameplay.

The window keeps sending movement and receiving authoritative projections while detail loads on an independent content handle. Verified bytes enter the existing `bundle_glb` / `Model::parse` / animated draw path, with no alternate parser or renderer. The content-addressed cache lives under the game configuration directory at `asset-cache/sha256`; every read is hash-verified. A corrupt cache entry is discarded and fetched again, and a corrupt download is rejected before atomic installation or import. Subsequent joins reuse verified files without requesting their bytes. Optional loading errors appear in the game's system log with retry/install guidance; the world remains playable. An invited client never falls back to locally installed art when the host lacks the capability.

game-server is followed by `branch = "main"` (Atlas 7.2.i1126); `Cargo.lock` records the commit a build uses. The content lane needs game-server's merged content lane, managed attachment, explicit owner-loopback binding and the read-only `MatchRuntime::simulation` view native character saves query (#1004), all on its `main`. Content requests are opaque application messages on an opt-in capability; existing peers without it retain gameplay and receive an actionable optional-detail error. No zone command, projection, observation or canonical format changed, so this adds no `PROTOCOL_ID` rotation. The existing fixed request bounds and game-owned hash closure do not create another registry or authoritative runtime.

`python3 scripts/smoke-hosted-native.py --assets` is the opt-in local journey through **two shipped native windows** on its own private Xvfb display (requires Xvfb alongside coturn). It clicks Host World, copies the actual OS clipboard invitation, pastes it into the asset-free guest installation, clicks Join World and owner Approve, then moves both characters and compares their authoritative positions. The guest begins with an empty cache and no embedded or installed cat fallback; the 180,265-byte glTF/resource closure is hash-verified, imported into that window's presentation and rendered while gameplay continues. Subsequent windows check zero-byte warm reuse, corrupt-cache refetch, corrupt-received hash refusal, revoked admission and continued hosting after owner-client exit. Bounded JSON receipts and the received-cat frame remain under `target/host-world-tmp/`; `MMORPG_SMOKE_FRAME=FILE.png` enables these opt-in window receipts and frame capture. Actual traversal between separate machines/networks remains #733's separate final acceptance.

Local Linux acceptance passed on 2026-11-14: the complete `--assets` journey covered cold transfer, warm reuse, both corruption cases, revoked admission, character continuity and graceful shutdown. A focused rerun after the loading/capture repair verified the **actual native window surface**, both movement directions and the 180,265-byte transfer during play. The capture reuses that window's GPU world; it does not create a second renderer. Separate-network MMORPG acceptance remains incomplete: the home/VPS guest was admitted and verified the cold bytes, but the full remote rendered-and-playable journey has not passed. Keep [#733](https://github.com/moenarch-games/mmorpg/issues/733) open for that acceptance.

## Prerequisites

Use the current stable Rust toolchain from rust-toolchain.toml (minimum supported Rust 1.99). The native client needs a supported Vulkan, Metal, Direct3D or OpenGL backend and a desktop window system. Linux builds use the standard winit X11/Wayland dependencies; no GTK/WebKit installation is required. Sound (kira on cpal) needs the ALSA development headers (`libasound2-dev`) to build; without an output device the client stays silent. Offscreen GPU verification also works with a software Vulkan implementation.

The smoke helper additionally needs Python 3 and OpenSSL. Rust integration tests use local ephemeral TLS credentials and sockets, and do not require a GPU or display.

## One-command verification

```sh
python3 scripts/smoke-native.py --window
```

The helper builds locked sources, creates a disposable certificate/key, starts a real host on OS-selected ports, waits for readiness, connects the client, resumes the same player on a new connection epoch, and reads back a rendered GPU frame of the vale, which must contain several colours with no single colour (such as the sky) covering three quarters of it. It also runs the explicit GPU health-bar test: restore two authoritative fixtures differing only in one creature's health, project them through core, and require visible pixel changes. With `--window`, it then opens a native game window for 120 frames. It stops its processes and removes temporary credentials on success or failure. Each native client run is limited to `--client-timeout` seconds (default 300: a cold client on a loaded machine took 71–124 s), and a timeout names the step.

The `#[ignore]`d GPU tests never run in CI (hosted runners have no GPU). So that a stale one is found (#1161), run this helper on a machine with a GPU once a week, and in any PR that changes the native renderer, its HUD, or a projection the HUD reads.

## Interactive play

Start a local host and connect one native client with one command:

```sh
./scripts/dev-native.sh
```

The launcher requires Python 3, Cargo, Git, curl and OpenSSL. It fetches `origin`'s default branch and fast-forwards to the latest merged revision before building. A checkout that already includes that revision keeps its local edits and commits. If updating would require integrating local changes or a divergent branch, it stops with an explanation; it never stashes, resets, forces or changes dependency pins. `--no-update` explicitly uses the current checkout without fetching Git source, including offline work with already prepared assets.

On first use, or when a cached native bundle is missing, the launcher runs `scripts/fetch-kits.sh` before Cargo. This asset-acquisition phase needs network access; once the bundles are present, later launches skip it. A direct `cargo build` needs only a prior `scripts/fetch-kits.sh`: the client reads the published Ranger files itself (#866).

It builds from its own checkout regardless of the calling directory, reuses a valid disposable certificate under `target/dev-tls/` (or creates one valid for 10 days), starts zone `1` at `https://127.0.0.1:4433`, waits for `/readyz`, and opens the client. It watches workspace source, shaders, embedded scenery and Ranger OBJ/manifest/material assets, Cargo manifests/lockfile, toolchain and `.cargo` configuration. An edit stops the owned host/client processes, rebuilds, then restarts them; edits during a build cause another build before launch. Failed builds remain visible and watching resumes after the next edit. Generated targets, logs and certificates do not trigger rebuilds. **Restarting resets the disposable zone and its development session.**

Closing the window or pressing Ctrl-C stops the owned host and its workers. `--no-watch` keeps a single interactive launch. To play at full speed, use `./scripts/run-native.sh` ([below](#optimised-standalone-build)).

Started from a shell outside the desktop session (an SSH login, a service, an agent terminal), the launcher takes `WAYLAND_DISPLAY`/`DISPLAY`, `XDG_RUNTIME_DIR` and `XAUTHORITY` from `systemctl --user show-environment`, falling back to a `wayland-*` socket in `$XDG_RUNTIME_DIR`; with no display at all it stops before building. It owns that host process, so do not use it while another local zone host is bound to ports `4433` or `8080`.

### Optimised standalone build

```sh
./scripts/run-native.sh                # fetch bundles, build, package into dist/mmorpg-native, launch
./scripts/run-native.sh --build-only   # only build and package
```

`run-native.sh` builds the current checkout once with the `dist` Cargo profile (release with fat LTO, one codegen unit, stripped; #1032), without Git updates, source watching or the disposable development host. `scripts/package-native.py` installs `mmorpg-client` and `mmorpg-zone-host` side by side with the host's optional art in `dist/mmorpg-native/` (`--out DIR` chooses another folder; each run replaces it), and the script starts the client from there. Choose a character and **Host World**: the client starts its sibling zone host itself and keeps the world in the configuration directory ([Host World](#host-world)). The folder is a complete game that runs without the repository; start `dist/mmorpg-native/mmorpg-client` directly next time. `--no-fetch` embeds the bundles already on disk, and arguments after `--` go to the client.

Release-based builds (`release`, `dist`, `cargo test --release`) embed the fetched asset-tooling bundles `build.rs` lists, so the packaged game needs no `web/public/`. The browser's WebGPU world (`mmorpg-webgpu`, the `fetched-bundles` feature on wasm32) embeds none: its page fetches them from the site and hands them over (#1382). Dev and test builds list the same files but read each bundle from the checkout's `web/public/` on its first use (#1326), which keeps the client's debug binaries small; `MMORPG_EMBED_BUNDLES=1` embeds them in a dev build too. Either way a missing bundle fails the build with the `scripts/fetch-kits.sh` hint.

The page hands its files over piece by piece (#1470), so `build.rs` marks every bundle essential or optional (`bundled::Art`). The static world's bundles are essential: a page holds them before a world starts. The bundles of unit art (the figures and bodies, the garment library, hair, the faction kit, beasts and animals) are optional: code decodes an entry of one only after `Files::ready` (or `Files::base_ready`) said its files are at hand, draws nothing for that unit otherwise (Atlas 6.2.i1470: no stand-in models), and fills a cache through `bundled::whole`, which keeps nothing made from a missing file. In the native client every answer is yes and nothing changes. Code that reads an optional bundle without asking panics on the page; `cargo test -p mmorpg-client --test presentation streamed_art::` runs the presentation as a page with nothing handed over (`bundled::withhold`) and panics the same way.

To exercise the exact launcher without leaving a window open:

```sh
./scripts/dev-native.sh --smoke
```

`--smoke` always runs once and cleans up. Add `--no-update` to verify the local checkout without fetching newer source:

```sh
./scripts/dev-native.sh --no-update --smoke
```

Browser tabs can join a local zone host too: `./scripts/dev-browser-online.sh` starts the host with the same certificate and ports and serves the page in [browser online mode](BROWSER_CLIENT.md#online-mode), which follows the session and resume rules below. Run it instead of this launcher, not beside it.

Run this command in another terminal for a second player after the launcher is ready:

```sh
cargo run --locked -p mmorpg-client -- --certificate target/dev-tls/cert.pem
```

The launcher's host listens on loopback only. To let **another computer on the LAN** join, start it bound to the host's actual IPv4 address, and transfer only the **public** `target/dev-tls/cert.pem` to that client (never `key.pem`):

```sh
MMORPG_BIND_IP=192.168.1.20 ./scripts/dev-native.sh   # on the host computer
cargo run --locked -p mmorpg-client -- \
  --url https://192.168.1.20:4433/game/matches/zone-1 \
  --certificate ./cert.pem
```

Replace `192.168.1.20` with the server machine's LAN address; the local window then joins through that address too. Allow inbound **UDP 4433** from the LAN in the host firewall. Anyone who reaches the host can join it: there is no authentication. Keep the launcher running (closing the host's local window stops its server). For friends who want to join in a browser without installing Rust, run `./scripts/dev-browser-online.sh --lan 192.168.1.20` **instead**; it serves an HTTPS game page and the same authoritative server. See [LAN browser hosting](BROWSER_CLIENT.md#play-together-on-a-local-network) for TLS and firewall setup.

Controls:

| Input | Action |
| --- | --- |
| W / S (or ↑ / ↓) | Run forward / backpedal |
| A / D (or ← / →) | Strafe left / right |
| Space | Jump (only from the ground) |
| F | Dodge roll along the held movement, or straight back standing still (#516; moved off Shift by #294) |
| X | Swim down while held (#274); held Space swims up |
| R | Release your spirit while dead |
| 1–9, 0 | Use action-bar slot 1–10 (the class kit in catalog order; the Arcanist's Ice Wall and Earth Pillar take 9 and 0); offensive abilities fire where the character faces, heals and buffs land on the selected friend or yourself |
| Shift+1–9, Shift+0 | The second action-bar row: slots 11–20, for class kits that outgrow the first ten (#294) |
| Q | Swing immediately where the character faces (#517, #636), with or without selection |
| G (hold) | A Warden's directed Heroic Strike: mouse motion picks side and height, release strikes (#154, #636) |
| Z (hold) | A Warden's shield guard: mouse motion picks the lane (#156) |
| T / K (hold) | With Settings → Wheels on: the fixed / context radial wheel; flick toward a sector and release, or tap and left-click; right click cancels ([controls](CONTROLS.md#radial-wheels-as-delivered-653), #653) |
| Left click | Select at the centre reticle in captured free look, or under the visible cursor while focused (a focused click on empty world clears the focus); does nothing during a held strike or guard; when free look has been released, the first world click recaptures instead (#636) |
| Right click | Cancel a held strike or guard without firing, otherwise cancel the cast (#636) |
| N | Cycle visible NPCs |
| E | Interact: the shared ladder (`mmorpg-client-model`'s `interaction.rs`, #1252) also used by the browser and its touch button: work a glyph (even armed), take a raid preparation step, inspect evidence, lift a load, act on or talk to the selected NPC in reach, skin the selected corpse, set a load down, use the door or seat, repair, help a raid's aftermath, mine a vein, else the selected NPC out of reach (never another) or the nearest NPC in reach |
| Enter | Focus chat |
| B / C / L | Toggle bags / character / quest log |
| Chat field | Enter sends (`/s`, `/y`, `/wave`, `/bow`, `/cheer`, `/laugh`, `/point`), Escape returns to the world |
| Interface clicks | Action-bar slots, Talk/Loot/Clear on the target frame, quest Accept/Complete with reward choice, Buy/Sell, bag move/split/merge/Equip, Unequip, Take all, Abandon, Release spirit |
| Context: Up / Down | Browse every quest, stock offer and bag slot |
| Context: 1 / 2 | Accept/complete the displayed quest or buy one displayed item / sell the displayed bag slot's whole stack |
| Context: Left / Right | Choose a quest reward |
| Quest context: H | Page through the authored dialogue and named objectives |
| Free-look mouse motion | Captured pointer steers the over-the-shoulder camera and facing; unfocused A/D remain strafes |
| Focused enemy | Camera and facing track the chosen living opponent; cursor is free to click action-bar/UI, A/D circle it |
| Mouse wheel | Zoom the camera |
| Escape | Close a context or open window first; otherwise open the game menu (Resume, Settings, Edit HUD, Reset Character with its cooldown's time left, Quit game) (#636, #1650, #1525, #1588); inside Edit HUD it cancels the draft |
| Strike or guard held | One mouse owner at a time (`mmorpg-client-model`, #636): motion aims the gesture; the Settings choice "Camera during a strike or guard" keeps the camera locked (default) or free |

The shoulder camera follows your chosen appearance. Its first view chooses an unobstructed heading as in the browser and stays above terrain. While the mouse is captured in free look, camera heading drives facing even at rest; a selected enemy no longer locks or turns the camera (#1318), so this holds with a target too. A/D always strafe. Running and strafing move at 6.3 m/s, backpedalling is slower. Losing focus clears held movement, and so does dying: while dead the client sends no held movement or jumps, and held keys take effect again once a projection shows you alive. Movement is sent on change and retransmitted at 20 Hz so a lost key-release datagram is corrected; each Space, Tab, F, Q, R or 1–4 press (or right click while casting) sends one command and is never replayed after a reconnect. Without `--class`, the window opens on the local character roster on its own selection stage (`stage.rs`: a floor, columns and a backdrop around the previewed character, under a fixed close camera) and neither builds the zone nor connects until you enter the world: Enter World starts building the zone's scenery and world on a background thread while the session connects and claims, once the first projection arrives that thread also composes one frame of the zone around the viewer (importing the trees, rocks, ground, buildings and unit models it draws and lowering the nearby static scenery), and the stage keeps drawing ("Entering the world…") through all of it. The first projection then enters the zone behind the stage: each stage frame uploads up to 8 ms of the zone's first frame into render-engine's `World` (`WindowRenderer::preload`), and the stage leaves once all of it is resident (#726). On an RTX 3060 Ti in a release build the longest stage frame during entry was about 120 ms (one 4096² tree texture inside render-engine's `World::add_texture`), where the first zone frame used to stall for about 3.5 s; `--class` and `--smoke` still pay that first frame at once. Pick a character or create one (name, class, body and headwear, with the browser's rules: 2–24 Unicode letters and combining marks, names unique under NFKC and case (`mmorpg-client-model`'s `character_name.rs`, #1245), at most 8 slots, lowest free `local-N` ID), change its headwear or delete it, and turn your avatar on a turntable preview (±15° steps, slider, Reset view) before entering. The roster is local presentation choice only, kept as versioned JSON in `roster.json` under `$MMORPG_CONFIG_DIR` or the platform configuration directory (`$XDG_CONFIG_HOME`/`~/.config/mmorpg`, `~/Library/Application Support/mmorpg`, `%APPDATA%\mmorpg`); an invalid file fails closed and is never overwritten, and no world progress is stored. Entering sends the existing `ChooseClass`; `--class warden|ranger|arcanist` and `--sex female|male` (male by default) skip it; the session sends `ChooseClass` with every heartbeat, under fresh sequences, until a projection shows a class (so a lost datagram cannot leave the character classless, also across reconnects), keys 1–0 use the class kit at the current selection, and right click cancels a running cast (#636). Keys 1–0 resolve through the shared `input-bindings-core` runtime (`controls.rs`): the same semantic actions, contexts and default keys as the browser (`ability.slot1`–`10` in `gameplay`, `combat.cancelCast` in a non-blocking `casting` layer pushed while the latest projection shows a cast), one use per press, no OS key repeat, and focus loss releases every held action. Escape never closes the window: it closes a context or window, otherwise opens the game menu, whose Quit game does (#636). The interface (`ui.rs`, #183) composes external [egui](https://crates.io/crates/egui) 0.37 through `egui-winit` and `egui-wgpu`, painted into the resolved frame after the world. It shows unit and target frames (health, class resource, XP, copper, auras, target cast and target-of-target), the cast bar and clickable action bar with cooldown/global-cooldown shading, a refusal banner, chat and combat logs, a rotating minimap with roads, water, buildings, unit dots and quest markers, the quest tracker and log, NPC quest dialogue and vendor windows, bags, the character pane, corpse loot and the dead state. Behind the windows, compact screen-aligned nameplates (name, level and a slim health bar, quiet for healthy idle friends and larger with a gold-edged bar for the selection, arranged within bounds by `mmorpg_client_model::nameplates`, #1651, Atlas 5.2.i1651) and NPC quest `!`/`?` markers hang above each presented unit's posed model head, and floating combat text (damage, criticals, periodic ticks, damage taken, heals, Absorb, Miss/Evade/Whiff, interrupts — the browser's `combat-text.ts` rules) rises over the unit each projection event concerns. Everything is read from the received projection, the retained self sheets and immutable content; each control sends an existing shared command and the zone validates it. egui receives pointer events always but the keyboard only while the chat field is focused: a press on a panel never reaches the world (releases always do), focusing chat retires held movement and actions, and focused buttons never swallow movement keys. B, C, L and Enter resolve through the same `input-bindings-core` catalog as the browser (`ui.toggleBags`, `ui.toggleCharacter`, `ui.toggleQuestLog`, `ui.openChat`). E (`world.interact`) opens the selected NPC's context and Enter only opens chat (#515). The title still shows status and context text.

A standard gamepad plays the window like Pages (`gamepad.rs`). Devices come from external [gilrs](https://crates.io/crates/gilrs) 0.11, through the `gilrs-azul` 0.11.3 fork, whose only differences are loading libudev at run time (no libudev development headers needed to build; without libudev there are simply no pads) and an unused serial accessor. Pads are sampled once per frame in W3C standard mapping and resolve through the same `input-bindings-core` runtime with the catalog both clients load, `content/settings/input-actions.json` (#1284: one file in `input-bindings`' registry format with the shared action ids, titles, contexts, keys, button/axis indices, 50 % threshold and 20 % axis deadzone hysteresis): the left stick runs and strafes and feeds the same held-movement path as W/A/S/D (the camera-facing rule included), A jumps, X swings the weapon (#517), Y releases the spirit, RB targets the next unit, LB draws or sheathes the weapon, the d-pad uses slots 1–4 (up, right, down, left), Select toggles bags, L3 the character pane, RT the quest log and B dodge-rolls (#516; while a cast runs it cancels the cast instead). Natively the right stick orbits the camera at an analog rate and Start talks to the selected NPC. Holding LT raises the Warden's shield guard (#156): the right stick's vertical picks the lane (up high, centred middle, down low, by the file's `guardLane` rule, which the browser reads too) and the camera stops tilting meanwhile; release lowers it, as in Pages. Native profiles saved before #1284 named the shared pad defaults `{action}.pad{n}`; loading renames them to the shared ids. While a window is open (bags, character, quest log, loot, an NPC context or character selection), a non-blocking `panels` layer gives B "close", the d-pad Shift+Tab/Tab focus movement and A Enter on the focused egui control; movement and other gameplay buttons still fall through. B never leaves the world: the native window has no character screen to return to. Window focus loss, a pad disconnect and every context change retire held pad actions (a still-deflected stick resumes, a still-held button does not fire twice), and pads are ignored while unfocused or typing.

Units use the browser's current class/sex looks, headwear variants, creature families and NPC-role models. Players, residents and wildlife use imported models. Breakables and training targets use shared procedural models; any other unit without imported art is not drawn. Movement, jump/turn, clip choice and spell effects derive from presentation time and received state. Reduced motion holds rest poses and suppresses transient animation. Health shows in the screen-space nameplates from projected health (#1651), not as world boxes. `MMORPG_NAMEPLATE_SHOTS=<dir> cargo test -p mmorpg-client --lib nameplate_evidence_shots -- --ignored` writes `day.png` and `night.png`: a selected wounded wolf, an idle wolf, a quest giver and four players at ordinary play distance with the interface over them. Target markers, unit names and class/resource/cast information remain presentation of authoritative projections. Remote units are drawn 2 ticks behind the newest projection through `mmorpg-client-model`'s `SnapshotHistory`, the interpolation the browser's presenter runs too (#1058, Atlas 6.1.i1058); the orbit camera's look, zoom, focus-following and ground rules (`mmorpg_client_model::camera`, smooth wheel zoom included) and the impact cues are shared the same way, and `camera.rs` only adds the field of view. Your living character’s body and the camera respond to local movement using the shared zone physics. Each authoritative projection reconciles that movement against its acknowledged sequence. Reconnect and zone handoff start a new prediction from the destination projection (#1508).

In ordinary solo combat against one Timber Wolf, the first standing Warden sword strike and aimed Heroic Strike can show local contact before the host's reply. The UI shows estimated target health and Rage until it reconciles. Shared combat keeps confirmed feedback, and every hit, death and progression result comes from the host.

The default endpoint is `https://127.0.0.1:4433/game/matches/zone-1`; `--start isendale` makes it `…/zone-2`. For another configured zone:

```sh
cargo run --locked -p mmorpg-client -- \
  --url https://127.0.0.1:4433/game/matches/zone-2 --zone 2 \
  --certificate target/dev-tls/cert.pem
```

For publicly trusted server certificates, omit `--certificate`; system certificate trust is then used. The client never disables certificate verification. `--smoke` connects, resumes the same session, and verifies a single offscreen GPU frame; `--frames N` limits a window run for lifecycle checks. Invalid configuration, incompatible tick rates/content, and failed connections exit nonzero.

### Load graph overlay (#1810)

F2 shows the load graph: per tier (T0 picker to T4 rest) every planned node coloured by state, the tier's totals, the loads still pending, unplanned loads the plan should have predicted, what held up the first world frame and a timeline of the longest loads. `MMORPG_LOAD_OVERLAY=1` opens it from the start. Shift+F2 writes the JSON export to `MMORPG_LOAD_REPORT` (default `load-graph.json` in the working directory); with the variable set, the first world frame writes it too. The native client reports `prepare_zone`'s steps, each bundle file's first read, the pipeline warm-up and the first frame's upload ([ADR 0024](adr/0024-load-graph.md)).

From the moment the selection stage shows, the client builds the zone's scenery, static world and nature and ground libraries off the window thread (#1811). Once Enter World names the look and the zone's first projection arrives, it composes the first view. A player who waits on the stage therefore enters with the zone already built. `MMORPG_LOAD_CAPTURE=<dir>` saves the window with the overlay and the export as `native-picker` (after `MMORPG_LOAD_CAPTURE_PICKER_FRAMES` stage frames, default 240) and `native-entered` (240 world frames in). With `MMORPG_LOAD_CAPTURE_ENTER=1` it also presses Enter World for the selected character right after the picker capture, and with `MMORPG_LOAD_CAPTURE_ENTER=host` Host World. These are the before/after runs of ADR 0024's step 2.


### Persistent pipeline cache (#1837)

On Vulkan the client creates its pipelines through a persistent pipeline cache (render-engine#391), so a second launch's warm-up loads compiled pipelines instead of compiling them.
- **Where:** the file is named by adapter, driver and wgpu version and kept in `$MMORPG_PIPELINE_CACHE_DIR`, otherwise the platform cache directory plus `mmorpg/pipelines` (`~/.cache/mmorpg/pipelines` on Linux).
- **When it's written:** atomically, after the warm-up and on exit.
- **Fallback:** a damaged or foreign file is replaced by a fresh cache, and other backends run without one.
- **Off switch:** `MMORPG_PIPELINE_CACHE=off` turns it off.

With the driver's disk cache off (`__GL_SHADER_DISK_CACHE=0`), the debug client's warm-up took 6.8–6.9 s without the cache and 1.86–1.89 s from it.
## Connection interruptions

While the window remains open, a transport timeout/local connection loss or five seconds without advancing snapshots triggers one resume attempt. The title shows “reconnecting to world” while the last known scene remains visible. Resume uses the same TLS configuration and endpoint, keeps the same player, retains command sequencing, and resets interpolation. It sends a stopped movement intent (keeping the last facing) and waits for acknowledgement before sending the current held input again. Jump presses made during the interruption are dropped.

Tokens stay in memory and never appear in CLI arguments or application logs. Session URLs must name a fresh hosted-match route without credentials, query parameters, or fragments. The server owns token rotation and expiry. Reconnect lasts at most ten seconds or the advertised grace period, whichever is shorter; it includes a 250 ms delay for server-side disconnect processing. That delay is best effort, not an acknowledgement protocol. The retained player may continue its last server-owned movement during the interruption until the stop reaches the server.

A rejected, expired, incompatible, or incomplete resume ends the session with an error. The client never substitutes a new player. The browser's online mode implements the same resume rules; browsers cannot tell a server's application close from a lost path, so it treats both as an interruption and relies on the host refusing a resume it will not grant. Protocol errors and server application rejections are terminal. Closing the window cancels a pending attempt. Resume after closing the application, server restart recovery, and live zone rerouting are not implemented.

## Current limits

- This is a connected gameplay/graphics slice, not a production account system. Sessions are anonymous, or claim a durable character without authentication on development/LAN and trusted-LAN hosts ([Zone host modes](#zone-host-modes)); only an [account host](#account-hosts) authenticates players, with a deployment-registered OpenID Connect client.
- Open and development hosts acquire no control-plane lease; do not run competing hosts for one zone. Only the PostgreSQL persistence and handoff modes take zone grants.
- Players are asset-tooling's Ranger humanoid (Atlas 6.3.7) and wolves, rats, boars, bears, cave spiders and marsh lurkers the `greyhaven-wildlife` kit's beasts (#889, embedded from `web/public/kits/greyhaven.wildlife`). Named residents and humanoid enemies wear their own garment library outfits and looks on the generic bodies in both clients (#1646), and their Ranger presets only without the library. `scripts/fetch-kits.sh` downloads the Ranger figures and their equipment file by file into ignored `web/public/characters/`; the client's `build.rs` embeds them as published, with the shared animation library, and fails with that hint while they are missing. Models are imported once with the `gltf` crate after `presentation/skinned/packed.rs` decodes their meshopt-compressed, quantized geometry with the `meshopt` crate and their KTX2 textures are transcoded (#866; shared animation targets bind by joint name), base colours and base-colour texels become vertex colours (the animals, beasts and monsters, #1001, #1962, and held and worn equipment, #1699, instead keep their whole glTF material and UVs and sample it per fragment: the base-colour, normal, metallic-roughness, occlusion and emissive maps, the factors and a `MASK` material's alpha cutoff, over the file's `TANGENT` or, without one, tangents generated from the UVs; an item publishing a `kit-lod-chain` draws its coarser levels by the figure's projected size and the graphics preset's bias, its pose sampled again when that size moves an eighth of an octave, #1699), and `presentation/skinned.rs` samples idle/walk/run/attack/death clips into a joint palette per unit, drawn over the shared bind-pose meshes and skinned on the GPU; items and plates at rest are static meshes baked once, and picking poses a clicked body on the CPU so it still hits the posed mesh. Every player, in every class, is drawn on the generic body of its body base (the man's or, since #1371, the woman's) in underwear, in its projected look (hair and colour, facial hair, face options and cosmetic morphs through the shared `PlayerLook` resolver, Atlas 5.1.i1371, 5.1.i1373: the hair kit's styles and beards, the man's painted stubble and the textured hair kit, which `build.rs` embeds from `web/public/characters/textured-hair.kit` when fetched, from the `units::hair` fit catalogue), dressed from the `humanoid-clothing` garment library through the shared resolver, merge and appearance cache (#1332, `presentation/skinned/garments.rs`, [RANGER_ASSETS.md](RANGER_ASSETS.md#generic-bodies-and-the-garment-library-1332)): one look merged once into one primitive per material family and texture layer, each sampling its layer and the layer's normal map per fragment, and the viewer's cloth and leather drops worn as library looks (#1338 f); every humanoid figure is placed at one scale, the collision height over the man's stature, so Tanner Hilda Brook keeps her stature. Each class wears its library outfit (asset-tooling #852) and the viewer's equipped armour drops their library looks; the class's own headwear shows under the `class` choice. Without the body or the kit, a player keeps the Ranger figure in the class's starter outfit (asset-tooling #379: the `class.<id>` preset's outfit variant, its armour plates and its `classTrim`; equipped drops as the knight's plate on their sockets). A Warden also draws the bundle's sword and shield, a Ranger its stowed bow and quiver, a Rogue the blackened dagger, the Arcanist the crystal staff and tome, the Cleric the flanged mace and the Necromancer and Druid their bone and gnarled staffs (asset-tooling #375, #379) at the `humanoid-sockets` sockets (placement × joint × socket each frame), and a standing Warden holding guard plays `Idle_Shield_Loop` (no layered upper-body blend: walking keeps the walk clip, and only the viewer's own guard is projected); models are cosmetic and never change bodies or hits. Pages presents the same models with plain three.js (`GLTFLoader`, `AnimationMixer`, socket parenting; `web/src/world/units/quaternius-units.ts`), where other players also wear their preset's face, hair and beards (players draw their own projected hair natively too; residents' beards are not drawn natively).
- World/model/environment parity acceptance is documented in [NATIVE_WORLD_PARITY.md](acceptance/NATIVE_WORLD_PARITY.md); paired rendered review and native application checks are required before release. Native world clicking, selected-person quest/vendor windows, unit/target frames, action bar, bags, character pane, loot, chat, quest tracker/log and minimap are implemented with egui (#183); the keyboard context and title text remain. The local character roster with appearance persistence and turntable preview, floating combat text and world-space nameplates/quest markers are implemented (#183). Gamepad access is implemented (#183). The Settings menu and character-scoped rebinding are implemented; see [client Settings](#client-settings-and-character-controls).
- The shared transport fragments oversized session snapshots and the client reassembles them per connection. The MMO projection policy keeps a bounded set of the most relevant units and packs as many unit records (`ENTITY_RECORD_BYTES` each) as fit the 1,077-byte single-datagram budget ([datagram byte budget](PROTOCOL.md#datagram-byte-budget)); additional projected sections require a separate protocol and budget change.
- The Greyhaven inn (#158) is this game's own `greyhaven-inn` kit (`kits/greyhaven-inn.md`, committed in `web/public/kits/greyhaven.inn`), which `build.rs` embeds. `mmorpg_presentation::buildings` places its entries, swings the door over 0.4 s toward the replicated state and hides the roof and ceiling while the viewer stands inside; both clients run it. A click on the door leaf (picked by its mesh) sends `UseDoor` to flip it, and E or gamepad Start with no NPC selected uses the door in reach; the zone decides.
- Each kit that several games share is held at one immutable `<release>-v<N>` build by its pin, `assets/kits/<release>.pin.json`, whose `into` is its directory under `web/public/` (#2104). `scripts/fetch-kits.sh` refuses it unless its tar has the pinned SHA-256, or, for the kits fetched file by file (#866), unless its `SHA256SUMS` has it and each file the one listed there. Renovate moves a pin in its own pull request; no build reads a moving release. `build.rs` finds the kits by those pins and fails on one it does not embed. Tests check that the entries the game places exist and load, not asset hashes.
- The Sunken Shrine (#431) is this game's own `shrine-kit` (`kits/shrine-kit.md`, committed in `web/public/kits/shrine.kit`); `content/greyhaven/dressing/sunken-shrine.json` places its modules over the zone's shrine colliders. It is an ordinary placed kit of `crates/mmorpg-presentation/placed-kits.json`, so `build.rs` embeds it and both clients draw it like every other placed kit, with no shrine-specific code; the roof slabs stay procedural rock.
- The Outpost's smithy (collider 102) and house 105 (#420) are the pinned `outpost-kit` release of moenarch-games/kit-places, unpacked into ignored `web/public/buildings/outpost.kit`; `build.rs` embeds every module and roof variant. `content/greyhaven/dressing/outpost.json` stores all adopted module placements, and `mmorpg_presentation::outpost_kit` passes them through the shared world-dressing reader to the existing placed-kit path. The offline layout exporter composes the data-defined house/smithy templates; runtime clients never derive these transforms from collider footprints. Doors stay closed and the existing gameplay bodies stay solid. Their procedural blockouts are `Motion::Fallback` parts of the static scene: the browser draws them until the kit loads (and keeps them if it fails); the native client, which embeds the kit, never shows them.
  Each adopted building has its own cosmetic wear, saved in the dressing data (the offline exporter preserves the original per-building values). When the bundle ships the kit's wear masks (`outpost.kit.wear-masks`, asset-tooling docs/outpost-kit.md#wear-masks), the browser ages each building in the kit's lit shader (`web/src/world/outpost-wear.ts`): plaster stains and muted clay (black pixel-only plaster holes stay suppressed, #801), greyed timber, moss, and roofs that drop scattered units to the kit's soft-edged brown recess from the roof masks' A (#1396). The wear rides in the batch's instance colour alpha, so every wear level draws in the pristine material's batch, and a bundle without masks draws pristine. The kit's KTX2 textures load through the shared `KTX2Loader` (transcoder in `web/public/basis`). The native client draws the pristine modules, and the authored fort with them, through the same library as the trees and rocks (`crate::nature`, one level each, #753) with their base-colour, normal and metallic-roughness textures (KTX2 transcoded by the `basisu` crate, as `crate::ground` does); baked into vertex colours, as before, their stone walls read flat grey. Picking still tests the modules' vertex-coloured draws (`bundle_glb` hands the `gltf` crate a PNG for each KTX2 image), which the frame carries as `occluders` without drawing them.
- The Outpost market square (#421) before house 106 is this game's own `settlement-props` kit (`kits/settlement-props.md`, committed in `web/public/kits/settlement.props`); `build.rs` embeds every prop. `content/greyhaven/dressing/market.json` stores the 23 committed prop transforms, including their surface heights, and `mmorpg_presentation::settlement_props` reads them through shared world dressing. The offline `export-market-dressing` example composes the data in `authoring/market-props.json` with the existing layout anchor; Blender export regenerates it when house 106 moves or is removed. The native client draws the props through the same library as the trees and rocks (`crate::nature`, #53), with their packaged base-colour, normal and metallic-roughness textures instead of baked vertex colours; the browser draws them through their glTF materials (`KitModules`). Core owns the existing solid market proxies (#577), independently of visual dressing; this migration leaves their geometry, paths, bench interaction and authoritative collision unchanged. Until the browser draws the bundle (or if it fails) the static scene shows a `Motion::Fallback` part of boxes from the descriptor's collision proxies; the native client, which embeds the props, never shows it. Entries with glTF node clips (#891: mill wheels and sails, the forge's bellows, signs, vanes, scarecrows) loop them in both clients: the native library imports each clip's node as its own piece (`crate::nature::movers`) and poses it beside its placement each frame, the browser plays the clips with an `AnimationMixer` per placement and re-reads the batched instances; emissive materials (the forge's and the spit's embers) glow in both.
- Greyhaven's rocks are drawn as blocks of kit-nature's pinned `limestone-rocks` release, unpacked into ignored `web/public/scenery/limestone-rocks.kit`. `mmorpg_presentation::nature::LIMESTONE_ROCKS` picks a block for each proxy and fits it into the rock's collider box. Only the art changed: a rock still collides as its `mmorpg_core::ROCK_PROXIES` hull.
- A kit whose descriptor declares a layered surface (#732, asset-tooling#567; first `limestone-rocks --surface layered`) draws its untextured pieces through a blend in both clients: `mmorpg_presentation::surface` parses the descriptor's `surface` block, picks Greyhaven's weathering (`GREYHAVEN_WEATHERING`, medium) and owns the blend of the `_SURFACE_MASK` vertex attribute (R soil, G moss, B grass, A cavity) over the shared library (`<kit>.surface-library`: limestone colour and normal, moss, soil) at each layer's `tileMetres`. The browser patches the pieces' `LitMaterial` with that blend, triplanar in object space per fragment (`web/src/world/layered-surface.ts`, numbers through `mmorpg-wasm`'s `kitSurface`). render-engine has no custom materials, so the native client (`crate::nature`) draws each piece as box-projected, normal-mapped limestone with the cavity shade in its vertex colours, plus a soil and a moss overlay on the same triangles, alpha-blended by vertex alphas that composite to the blend's weights; the overlays cast no shadows and drop out while a level cross-fades. A baked kit draws as before. No layered release is fetched yet: to try one, unpack a locally built `limestone-rocks-layered.kit.tar` into `web/public/scenery/limestone-rocks.kit`.
- Greyhaven's brook, inflow and outlet are dressed from kit-nature's pinned `river-stones` release, unpacked into ignored `web/public/scenery/river-stones.kit` and placed by `mmorpg_presentation::river` along the drawn water course. The village brook goes underground at a limestone sink (`river::sink`, collider `brook::SINK_ROCK`), one authored point before the physics lane ends at the old drain, which lies unseen behind the rock.
- The optional discoveries (#913) are dressed from this game's own `discoveries` kit (`kits/discoveries.md`, committed in `web/public/kits/discoveries.kit`): `content/greyhaven/dressing/discoveries.json` places the hunter's cache, the Greyfang lookout (its brazier lit) and the fen supply cache, drawn as an ordinary placed kit (`crates/mmorpg-presentation/placed-kits.json`) in both clients over their generated colliders (65150–65160; `collision.py` now also takes the kit's `walkable` deck and `ladder` proxy boxes). The chest, crates and brazier show one state for everyone, and the lit brazier's point light is not used yet.
- The sandstone steading (#683.Q1, `docs/GREYHAVEN_REGION.md`) is built from the pinned `sandstone-kit` release of moenarch-games/kit-places, unpacked into ignored `web/public/buildings/sandstone.kit`: `content/greyhaven/dressing/sandstone.json` places each module of its cottage and workshop, drawn as an ordinary placed kit (`crates/mmorpg-presentation/placed-kits.json`) at the kit's one `default` level, in both clients over their generated colliders (65200–65252, and the crag kit's rock scar behind them 65253–65258; `collision.py` takes the closed door leaf as solid and a roof proxy as its gable prism).
- The camps, stockades, watchtowers, the Redbrand quarry's line, winch and crane, the jetty, graves and fields are dressed from this game's own `greyhaven-workings` kit (`kits/greyhaven-workings.md`, committed under `web/public/kits/`) and the reeds from asset-tooling's rolling `greyhaven-marsh-plants` release, both ordinary placed kits: `content/greyhaven/dressing/workings.json`, composed by `examples/export-workings-dressing.rs`, which also stands the last block-built houses, barns and windmills in the kits that draw the others. What stands over a collider names it as its `fallbackCollider`: the zone keeps colliding with the procedural models' shapes, which the art keeps to. The kit's moving pieces are the unit presenter's (`mmorpg_presentation::units::workings`): traps, crates and barrels and what they break into, the practice targets' roundel and plate, the merchant's handcart, loads, the mill's hoist and sails, Ice Walls and Earth Pillars, boards that break and what Rogues throw. The native client draws them from the placed kits' library; the browser's WebGL page as instanced meshes (`web/src/world/kit-pieces.ts`), and until they load as plain boxes. `MMORPG_WORKINGS_SHOTS=DIR` with the ignored test `workings_shots` stages each of them for review.
- The Wolfrun Den (#912) is dressed from this game's own `wolf-den` kit (`kits/wolf-den.md`, committed in `web/public/kits/wolf-den.kit`): `content/greyhaven/dressing/wolfrun-den.json` places its `den-mouth` facing the pack's resting slots, a `bedding-patch` and two `bone-scatter`s, drawn as an ordinary placed kit (`crates/mmorpg-presentation/placed-kits.json`) in both clients. The mouth's `collisionProxies` boxes become its generated collider (65137) through `content/greyhaven/authoring/collision.py`; the art always draws over it, so the collider shows no stand-in. The Redbrand Bandit fighting plays the sword footwork (`Sword_Sidestep_L`/`_R`, `Sword_Hop_Back`) when its projected travel goes sideways or back from its facing (#945's flank and fall-back), paced to the travel; the zone moves it.
- Greyhaven's trees, rocks and bushes (#49, #596) are kit-nature's pinned `greyhaven-nature` release, unpacked into ignored `web/public/scenery/greyhaven.nature`; `build.rs` embeds every entry's `default`, `lod1` and `lod2` and the `nature-descriptor`. `content/greyhaven/dressing/nature.json` (#683) places each scenery tree (oaks and birches the broadleaf, pines the conifer) each bush (a hashed pick of the round, spreading and upright bush, scaled uniformly to the procedural bush's volume, walk-through foliage) and each rock that is not climbing rock (the shore rocks and boulders keep their procedural rock and worn handholds, #512) where the procedural model stood, each turned, picked and tinted ±4 % by one hash of its collider or position (#1675: trees and bushes turn freely, collider rocks by quarter turns that keep them in their box; the native client draws a tint as its own material, the browser as instance colour); `mmorpg_presentation::nature` reads it through shared world dressing, and its `Lods` picks each placement's level from the descriptor's `lodSelection` (projected bounding-sphere diameter over viewport height, with 8 % hysteresis; the two trees take `nature::TREE_MIN_SCREEN_SIZES`, nearer than the descriptor's, #615) and cross-fades a switch over 0.35 s; while the camera rests and nothing fades it evaluates no placement and reports the result unchanged (#593). The native client imports the entries once (`crate::nature`: textures with mipmaps, normal maps, alpha masks) and uploads them once into render-engine's `World`, whose `prepare` frustum-culls the instances per view; a fading level draws a dissolve copy of its mesh (per-vertex alpha noise through a masked material), the browser a screen-door dither (`web/src/world/placed-kit.ts`) on separate instanced meshes, so settled trees and rocks draw through their plain glTF material and keep early depth testing. A loose rock collides as its bundle rock's `collisionProxy` convex hull (`mmorpg_core::RockShape`, transcribed in `mmorpg_core::ROCK_PROXIES` and checked against the embedded descriptor) fitted into its collider box, which stays the zone's footprint; physics-engine has no hulls, so the physics A/B comparison collides rocks as their boxes on both backends. Until the browser draws the bundle (or if it fails) the static scene shows the procedural trees, rocks and bushes (`Kit::Nature` fallback groups); the native client never does. `outpost_frame_time` measures the hub and the woods.
- Greyhaven's ladders, climbable ropes and climbing ivy (#621) are this game's own `climbing-kit` (`kits/climbing-kit.md`, committed in `web/public/kits/climbing.kit`). `build.rs` embeds every part's `default`, `lod1` and `lod2` and the `climbing-descriptor`. `mmorpg_presentation::climbing` places them: each ladder collider is a stack of `ladder-section`s under a `ladder-top` whose parapet top is the tower top. Each rope collider is a `rope-end`, `rope-section`s and a `rope-anchor` with its axis 0.3 m off the face. Ivy is `vine-strip`s under a `vine-top`, placed by the world dressing on climbable rock. The native client draws the parts through the same library and `Lods` as the trees and rocks (`crate::nature`). The browser draws them through `web/src/world/placed-kit.ts`, as it draws the nature bundle. Until the browser loads the kit it shows the procedural ladders and ropes (`Kit::Climbing` fallback groups) and no ivy. On a ladder, `units::imported::Playback` follows the rung grid (`climbing::rung_offset`) with the `Ladder_*` loops' phase, and a still climber is drawn up to 0.15 m higher or lower so the hold's hands meet the rungs.
- Greyhaven's crags wear kit-nature's pinned `crag-kit` (#668), unpacked into ignored `web/public/scenery/crag.kit`. `build.rs` embeds its five sculpted outcrops with their levels and the `crag-descriptor` (not the box modules or the macro texture). Every level the descriptor's `lodBake` lists draws as its variant baked from the most detailed source (#1791, asset-tooling #1024, #1038: `default.baked` to `lod3.baked`, `mmorpg_presentation::lod`), its normal map in object space (render-engine #329, read from the glTF material's `extras.normalMapSpace`, without tangents) beside the bake's occlusion; the monuments kit's `lod2.baked` and `lod3.baked` draw the same way in both clients. The outcrops (#683) are placed by the world dressing data (`content/greyhaven/dressing/`, `mmorpg_presentation::world_dressing`); the Bandit Highlands' eighteen crags are groups of them (#1195, `content/greyhaven/dressing/crags.json`, composed by `content/greyhaven/authoring/crags.py`), climbable buttresses and talus with a little of the climbing kit's ivy, or sheer spires. Their collision is generated from the same art, so a climber's hands meet the drawn rock with no stand-off push. While the kit is not drawn, their generated collision surface is the visible stand-in (`Kit::Crag` fallback groups). The Redbrand Hollow's cliffs are authored meshes and keep their own rock skin.
- Greyhaven's ambient cat, dog and rodent (#419) are this game's own `greyhaven-ambient-animals` kit (`kits/greyhaven-ambient-animals.md`), committed in `web/public/kits/greyhaven.ambient-animals`. `mmorpg_presentation::ambient` walks each round a small authored loop (cat by the inn, dog before the Millbrook farmhouse, rodent by the barn crates) as a pure function of the presentation clock with `Idle`/`Walk` clips; both clients skin and draw them. They are cosmetic: no unit IDs, AI, collision, picking or replication; a bundle that fails to load leaves them absent. Its farm animals (#849), the rolling `greyhaven-farm-animals` release in `web/public/scenery/greyhaven.farm-animals` (keys `greyhaven.farm.*`), graze by the barns of Millbrook Farm, Barrowdown, the three hamlets, the Ford Inn and Westmere Lodge the same way: cows, horses, donkeys, pigs, sheep, goats and chickens, which after turning at each rest play `Eat` (a model without it, the pig and sheep, keeps `Idle`). The web loads each species once and clones it per animal; the native client embeds the bundle. The wildlife (#857), the rolling `greyhaven-wildlife` release in `web/public/kits/greyhaven.wildlife` (keys `greyhaven.wild.*`), roams the wilder ground the same way: deer by the hunters' camp, Westmere and the Delving Workings, boar in the hunters' woods, foxes, rabbits on the meadows, crows by the fields and a songbird; it has no herons or ducks yet, for want of clear shore ground. Both clients draw every animal with its released base-colour texture sampled per fragment at its authored roughness and no metal (#1001; the browser through `LitMaterial.fromGltf`, the native client through render-engine's `StandardMaterial`).
- Every content change moves the content revision (a hash of the content) and every format change moves the protocol ID ([ADR 0006](adr/0006-merge-safe-format-identities.md)). Recovery bundles captured with other content or another format cannot be silently reused; arrange an explicit migration or fresh development state.
- Sound (#447, Atlas 6.6.37) is the shared [game-audio](https://github.com/moritzbrantner/game-audio) director on its kira backend, playing asset-tooling's CC0 pinned `combat-sounds` release (asset-tooling#297), unpacked into ignored `web/public/sounds/combat-sounds` and embedded by `build.rs`. `mmorpg_presentation::audio` maps each received projection to cues, the same mapping Pages plays: hits (`combat.hit`, `combat.hit.defeated`), hurt, blocked, guard broken, the viewer's whiff, refused intents, the viewer's defeat, and a wind-up cue for Stomp, Redbrand Whirl, Overhead Smash, Reaver's Sweep and Last Command, and a quieter `beast.windup` when a beast begins a heavy attack or a wind-up of at least 0.75 s (a charge, pounce or dive, #1770). Only units in the projection sound; cue keys (zone/tick/event index) keep a reconnect or late projection silent; a wind-up fades on interrupt, death, leaving interest or an overdue resolution. The listener is the camera, audio suspends while the window is unfocused or minimised, and Settings → Audio (master, effects, interface volume, mute) reaches the mixer through the `settings` audio adapter. The wind-up uses the bundle's counter-open chime until a dedicated wind-up sound exists. Audible playback is not checked by tests.
- Spell effects are particles, light and glowing shapes that `mmorpg_presentation` lays out for both clients; [kits/spell-sprites.md](../kits/spell-sprites.md) says where each part lives. Their modelled pieces, the shots in the air and the vines and ice that hold a unit (#894, #956), are this game's own `spell-effects` kit, committed in `web/public/kits/spell.effects` and embedded by `build.rs`. `presentation::kit_effects` poses their nodes on the CPU and bakes their morph targets at 17 weights.
- The frame renderer compiles the zone's pipeline variants before the first frame (#1758, render-engine #322's declared warm-up): the kits' materials, the skinned figures, the water and the sky; the particle and underwater pipelines compile when first drawn. With a warm driver shader cache this costs milliseconds. With an empty one (first launch, or after a driver update; RTX 3060 Ti on a loaded machine) the warm-up took 36 s for 45 pipelines and the first frame 8.8 s instead of 33.8 s, so the first frame came later overall (about 51 s instead of 36 s) but play no longer stalls on compiles; the Outpost's first frame took 161 ms instead of 544 ms.
- render-engine `07d4ea1` (#1791, [review](reviews/render-engine-bump/README.md)): the masked depth prepass (render-engine #334) shades cut-out cards only where they are seen (the woods 20.1 → 11.9 ms GPU at 1080p on high), the grass field's clump-shaped blades, canopy depth, sheen and broad blades (`grass::Species::broad_blades`) over partial coverage still thinned evenly (`grass::Species::cover_clumping`, render-engine #375; the tussocks half by clumps), generated tangents with glTF's bitangent sign (#363), and the trees' and bushes' crown volume (render-engine #353): the nature kit's trees and bushes and the old-growth kit's ancient trees (`foliage::has_crown`) shade their leaf cards, impostors and canopy cores by one ellipsoid fitted to the full-detail cards' glTF bounds (`crate::nature::crown_of`; the kits declare none), their bark by its interior shade alone, natively and in the WebGPU world (+0.0–0.15 ms GPU). `MMORPG_PROFILE_VARIANTS` takes `aa=taa|msaa` and `crown=off`.
- Linux is the exercised desktop platform in this change. Windows/macOS builds and installers remain unverified.

## Validation

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo build --workspace --all-features --locked
python3 scripts/smoke-native.py --window
```

Native smoke also paints the egui interface over a projected world (`the_egui_interface_paints_over_the_native_world`); `MMORPG_SMOKE_FRAME_DIR` saves it as `interface.ppm`.

The live convention stack for this change resolved to sourceRevision `e6acb5310afaf15c0cba24f87108f5f4ad1bedc3`. No existing locked package identity was removed during native dependency acquisition.

Native resume was implemented from repository baseline `80acad9d0d810fd048019fd824d42a1633774953`. At that baseline the shared `game-server` pin was `769de47005cc37891011fc76ae183c18b7c5e0ae`; game-server is now followed by its `main` branch, and `Cargo.lock` records the current commit. The client now directly declares the already-locked `url` 2.5.8 parser; no locked package version changed.

Health-bar slice (#71): rendering keeps the existing instanced-box path with at
most 16 model boxes and two bar boxes per admitted unit plus one target marker
(1153 at the core projection cap of 64; `MAX_SCENE_BOXES`). Oversized presentation input fails before history changes.
No gameplay, projection bytes or scenery identity changes. The optional
`MMORPG_SMOKE_FRAME_DIR` environment variable saves the full/damaged GPU fixtures
as PPM files during native smoke. These are test artifacts, not gameplay state.
Resolved conventions sourceRevision: `46d8793bb3034326561f876dcc67dbaa5aa1e432`.

`ClientSession::send_command` carries `ZoneCommand::Loot`, a projected corpse's creature ID/death tick
through the shared command transport. It owns no eligibility or settlement rules.
A real two-client acceptance test refuses a non-owner, credits the owner once,
resumes the session and refuses a duplicate without changing copper or the bag.
This API does not add a native loot-window control.

Native world selection queries the last drawn model parts and the uploaded terrain, water and prop geometry through pinned `3d-lab::three_d_projective::picking`. The client retains EntityRef ownership; health bars and target markers are not selectable bodies. As in the browser (#369), selection is forgiving (#370): an exact hit always wins, but a click that hits nothing selectable may still select a creature, NPC or the inn's door leaf when it lands within 8 logical pixels of that target's projected bounds and the target stands in front of whatever the ray did hit, so walls, roofs, terrain and other players still block. Among several near misses the smallest miss wins, then the target nearer the eye. These proxy boxes are presentation-only; colliders, zone selection and wire formats are unchanged. NPC context uses existing content and received quest/bag sheets, advertises navigation in the window title, and sends existing quest/vendor commands only after a deliberate action. The zone validates state, reach and settlement; refusals remain visible in the context. Focus/leave/cancel retires armed clicks through the shared input runtime; reconnect retires one-shot interactions along with the existing combat presses.

## Zone host modes

`mmorpg-zone-host` serves one or more zones in one process. Its environment selects one mode; the modes do not combine:

| Mode | Selected by | Characters | Zone authority | Recovery |
| --- | --- | --- | --- | --- |
| Open host | default | anonymous sessions | none: no control-plane lease | optional bundle and baselines (`MMORPG_RECOVERY_DIR`) |
| Development/LAN characters | `MMORPG_CHARACTER_DIR` | [file records, unauthenticated claims](#durable-development-characters) | a process-held directory lock; no control-plane lease | bundle and baselines, by default at `<character-directory>/zone-recovery` |
| Host World | `--local-world SAVE_DIRECTORY [--start ZONE_NAME]` (started by the client) | the save's character directory | the save's `world.lock` | the save's bundle and baselines ([Host World](#host-world)) |
| Crash-durable persistence | `MMORPG_PERSISTENCE_MODE` (`postgres` build) | PostgreSQL | zone grants from the PostgreSQL directory | journal and S3 checkpoints ([below](#postgresql-journals-and-s3-checkpoints)); hands characters to peer zones when `MMORPG_TRANSFER_LINK` is set |
| Trusted-LAN handoff | `MMORPG_HANDOFF_DATABASE_URL` (`postgres` build) | PostgreSQL, shared by the hosts | zone grants from the shared PostgreSQL directory | journal in the shared PostgreSQL, checkpoints in `MMORPG_CHECKPOINT_DIR` ([below](#trusted-lan-handoff-hosts-145)) |

Either PostgreSQL mode adds `MMORPG_WORLD_INVITES` for a [dedicated world with invitations](#dedicated-world-invitations): guests then join through its link, and unauthenticated character claims are refused. Either mode instead adds `MMORPG_PUBLIC_URL` to take part in [routed fleets](#routed-fleets-1356).

Both PostgreSQL modes are the same durable host (#1139): hot zone state in memory with snapshots, logouts and handoffs written under the zone grant ([ADR 0023](adr/0023-hot-zone-state-cold-database.md)), and cross-zone handoff with the peer hosts. They differ in storage: production's standbys and S3, or the trusted LAN's one shared database and a checkpoint directory. When both variables are set, `MMORPG_PERSISTENCE_MODE` wins. Do not run two open or development hosts for the same zones: neither acquires a lease, so nothing stops two writers.

Provide a TLS certificate and key, then start one process hosting one or more zones:

```sh
MMORPG_ZONE_IDS=10,11 \
MMORPG_CERT_PEM=cert.pem \
MMORPG_KEY_PEM=key.pem \
MMORPG_RECOVERY_DIR=recovery/zone-host \
cargo run --locked -p mmorpg-game-server --bin mmorpg-zone-host
```

The host uses one WebTransport listener (port `4433` by default) and routes sessions under `/game/matches/zone-<id>`. Operational HTTP status is exposed separately on port `8080`:

- `/healthz` reports process liveness;
- `/readyz` reports whether at least one hosted zone can accept sessions;
- `/status` reports host capacity and per-zone readiness;
- `/matches/zone-<id>/readyz` and `/matches/zone-<id>/status` expose a single zone's operational projection.

These endpoints consume `game-server` host state and never mutate or redefine zone gameplay authority. Configuration is explicit through `MMORPG_ZONE_IDS` (default `1`), `MMORPG_BIND_IP` (default `127.0.0.1`), `MMORPG_PORT`, `MMORPG_STATUS_PORT`, `MMORPG_CERT_PEM`, `MMORPG_KEY_PEM`, `MMORPG_RECOVERY_DIR`, `MMORPG_CHARACTER_DIR`, `MMORPG_ROUTE_PREFIX`, `MMORPG_RECONNECT_GRACE_TICKS` (default 20 s) and `MMORPG_DRAIN_GRACE_MS`; recovery is opt-in, and invalid configured values fail startup instead of silently falling back.

**Bind address and claims (#1141).** Every mode except Host World listens on `MMORPG_BIND_IP`, by default loopback (`127.0.0.1`), so only this machine reaches it; the status port follows the same address, and the host logs the address it serves. Set it to a LAN interface address (or `0.0.0.0` for every interface) to let other machines join. **Character claims are unauthenticated except on an [account host](#account-hosts):** a claim is a class and a `CharacterId` the client chooses, so anyone who reaches a character-storing host can play any character it is not already serving, and an unknown ID creates a durable character. The PostgreSQL persistence mode therefore refuses a non-loopback address unless `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS=1` acknowledges this. In character-storing modes, at most 32 sessions per zone may wait for their claim at once, and a session that has not claimed a character within 30 seconds is removed and its connection closed, so unclaimed connections cannot fill a zone.

When `MMORPG_RECOVERY_DIR` is set, graceful `SIGINT`/`SIGTERM` shutdown writes one atomic recovery bundle for the complete configured zone set. Restarting with the same zones restores simulation, command-sequence, and reconnect state, then consumes the old bundle. A missing zone, an extra zone, or corrupt recovery data fails startup closed instead of partially restoring a host. While the host runs, the baselines beside it (`<MMORPG_RECOVERY_DIR>.baselines/`) take its place, so a crash loses about a second ([ADR 0026](adr/0026-stored-baselines-without-a-database.md)); the PostgreSQL persistence mode also survives the loss of the machine.

`MMORPG_CHARACTER_DIR=target/dev-characters` enables unauthenticated development/LAN character claims from both clients. The host owns exclusive character leases and commits outside the tick; a second process cannot open the same local directory. Clients persist globally distinct online IDs for their local roster slots. This mode reacquires restored leases before serving and commits final records from stopped recovery before releasing them. Content or schema incompatibility fails closed; choose an explicit development reset or migration rather than silently discarding saved data. See [the admission decision](adr/0003-development-character-admission.md).

## Durable development characters

Set `MMORPG_CHARACTER_DIR` on the zone host to enable development/LAN character
storage, for example:

```sh
MMORPG_CHARACTER_DIR=target/dev-characters ./scripts/dev-native.sh
```

The selected roster character claims its server record before gameplay starts.
Its stable online identity is kept in `online-character-ids.json` beside the native
roster; the file contains IDs only. A roster slot with an online identity is never
reissued after deletion. Normal window exit commits/releases the character; network
interruption uses the existing reconnect path. Anonymous hosts remain compatible.

With `--class`, the native client uses a stable per-profile identity for that
class/sex. `--character-id ID --class ranger` explicitly names a development record
instead, for example to resume the same character from another trusted device.
Claims are unauthenticated; this mode is for a single development/LAN host, not a
public deployment. [Ownership and recovery](adr/0003-development-character-admission.md)
remain server responsibilities.

## PostgreSQL journals and S3 checkpoints

Build the host with `cargo run -p mmorpg-game-server --features postgres --locked --bin mmorpg-zone-host`.
`MMORPG_PERSISTENCE_MODE` selects the storage composition; setting it on a build without that feature fails explicitly.
It cannot be combined with `MMORPG_CHARACTER_DIR` or `MMORPG_RECOVERY_DIR`.
With `MMORPG_TRANSFER_LINK` set the host also hands characters to and from its peer hosts' zones (#1139), configured as for the [trusted-LAN handoff hosts](#trusted-lan-handoff-hosts-145) (`MMORPG_ZONE_ROUTES`, `MMORPG_HANDOFF_TIMEOUT_MS`, `MMORPG_DEPTHS_GRACE_MS`), with the handoff records, parties and depths runs in the coordinator database; such a host keeps its zones loaded instead of suspending empty ones.
Both clients keep their existing character-claim protocol. Identity remains the existing unauthenticated development/LAN contract; this does not select a public authentication service or deploy a fleet. The host serves loopback unless `MMORPG_BIND_IP` names another address, and then only with `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS=1` ([bind address and claims](#zone-host-modes)).

Configure distinct login roles granted the migration-created roles below, on one PostgreSQL deployment with a physical standby:

| Environment variable | Connection / role |
| --- | --- |
| `MMORPG_COORDINATOR_DATABASE_URL` | Primary, `mmorpg_zone_coordinator` |
| `MMORPG_COORDINATOR_STANDBY_URL` | Designated physical standby, coordinator role |
| `MMORPG_CHARACTER_STANDBY_URL` | Same standby, read-only `mmorpg_character_profiles` |
| `MMORPG_ZONE_DATABASE_URL` | Primary, `mmorpg_zone_journal` |
| `MMORPG_ZONE_STANDBY_URL` | Same standby, zone-journal role |
| `MMORPG_HOST_ID` | Host/process identity; reacquisition always advances its zone epoch |
| `MMORPG_CHECKPOINT_S3_ENDPOINT`, `MMORPG_CHECKPOINT_S3_BUCKET` | S3-compatible checkpoint destination; provision the bucket first |

Credentials follow the S3 SDK's provider chain, including `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY`.
`MMORPG_CHECKPOINT_S3_REGION` defaults to `us-east-1`; local HTTP needs explicit `MMORPG_CHECKPOINT_ALLOW_HTTP=1`.
The initial tested provider is RustFS `1.0.3@sha256:9ca9559533b537d10482fe923288b676ad08f92a7069d9a17327fbae3cab688b`.

Use `MMORPG_PERSISTENCE_MODE=migrate` with `MMORPG_MIGRATION_DATABASE_URL` pointing to a privileged migration connection before starting the host ([migration and TLS](#postgresql-migration-and-tls)). Normal startup never changes schemas. A release whose protocol ID or content revision differs from the world's checkpoint refuses to serve it; `MMORPG_PERSISTENCE_MODE=upgrade` (same migration connection, `MMORPG_ZONE_IDS`, the S3 checkpoint settings or `MMORPG_CHECKPOINT_DIR`) converts each stopped zone and exits ([ADR 0015](adr/0015-persistent-world-upgrades.md), [runbook](DEPLOYMENT.md#upgrade-and-rollback)).
Then use `bootstrap` for a new stream, and `recover` for subsequent starts. Bootstrap refuses an existing checkpoint; recovery never silently creates or resets a world.
Graceful termination checkpoints committed state, stops/join storage workers, then retires ownership. A crashed host needs explicit `retire` after its process is stopped: configure one zone, `MMORPG_EXPECTED_ZONE_EPOCH`, and `MMORPG_CONFIRM_SOURCE_STOPPED=1`.
`reset` also requires that confirmation and already-retired assignments; it publishes a verified empty-world checkpoint in a new timeline while preserving character records, world identity and grant receipts.
`profile` with `MMORPG_PROFILE_CHARACTER` prints committed character progression from the standby without starting or locating a zone host.

Operational limits are configurable, not performance ratchets:

| Setting | Default |
| --- | ---: |
| `MMORPG_GRANT_TTL_MS` / `MMORPG_GRANT_RENEW_MS` | 30000 / 10000 |
| `MMORPG_PERSISTENCE_TIMEOUT_MS` / `MMORPG_CHECKPOINT_TIMEOUT_MS` / `MMORPG_COMMIT_TIMEOUT_MS` | 5000 / 5000 / 25000 |
| `MMORPG_CHECKPOINT_INTERVAL_TICKS` (ADR 0023: how often a zone snapshots its state and every in-zone character; a crash rolls back to the last snapshot) | 600 (10 s at 60 Hz) |
| `MMORPG_CRASH_LOSS` (ADR 0023: `selective` logs important outcomes at once and transient state periodically to a local write-ahead log that recovery applies to the last snapshot; `snapshot` rolls back to the last snapshot, `events` also writes every reward at once, `wal` logs every input and replays it, a diagnostic baseline) | `selective` |
| `MMORPG_WAL_DIR` (`selective` and `wal`, required: a directory on the host's own disk) / `MMORPG_WAL_SYNC_MS` (how often the log is synced: what a power loss may lose) / `MMORPG_WAL_TRANSIENT_TICKS` (`selective`: how often position and other transient state are logged) | none / 100 / 300 (5 s) |
| `MMORPG_MAX_UNCOMMITTED_MS` (#1449, ADR 0023: how far a zone's storage worker may fall behind its ticks before the world slows, 0–10000) | 1000 |
| `MMORPG_CHECKPOINT_MAX_SNAPSHOT_BYTES` (canonical zone snapshot of one checkpoint, at most 64 MiB) | 8388608 |
| `MMORPG_JOURNAL_MAX_BATCH_BYTES` (one batch handed to the storage worker) / `MMORPG_JOURNAL_MAX_RETAINED_BYTES` (a journal suffix a world written before ADR 0023 recovers once) | 16777216 / 67108864 |
| `MMORPG_JOURNAL_MAX_BATCHES` / `MMORPG_JOURNAL_MAX_REPLAY_TICKS` | 900 / 1800 (30 s) |
| `MMORPG_CHECKPOINT_MAX_COMPRESSED_BYTES` / `MMORPG_CHECKPOINT_MAX_DECODED_BYTES` | 16777216 / 67108864 |
| `MMORPG_MAX_REWARD_RECEIPTS` / `MMORPG_MAX_TICK_GRANTS` (#1112: 256 receipts and 4 zone payouts per player of the 512-player zone; lower values slow payouts or refuse admission, never stop the zone) | 131072 / 2048 |

Hot zone state lives in the host's memory ([ADR 0023](adr/0023-hot-zone-state-cold-database.md), game-server ADR 0018): players see every tick at once, and ticks, acknowledgements and claims never wait for the database. Each zone's storage worker takes the zone's batches in order and writes only cold state, fenced by the zone grant: a claim's lease, a logout's or ended session's final record and grants, handoff steps, and every `MMORPG_CHECKPOINT_INTERVAL_TICKS` a snapshot (the checkpoint object, then its reference with every in-zone character's record, grants and revision in one transaction); under `MMORPG_CRASH_LOSS=events` also the record of each character a batch paid a reward; under the default `selective` each in-zone character's latest record goes to a local write-ahead log with the batch that changed its durable progress or paid it a reward, and every `MMORPG_WAL_TRANSIENT_TICKS` when only its position or other transient state changed; under `wal` every batch's accepted inputs, sessions and the worker's character facts go to that log instead. Both write off the tick path, and a new segment starts with every snapshot. A crash rolls the zone back to its last snapshot (under `selective`, then writes each character's latest logged outcome to the store once and continues its session from it; under `wal`, replays the log to its last whole tick; both snapshot before serving): recovery continues each character the store still holds at its snapshot revision and ends any other session without a write (it logs in again from the store), so logouts and handoffs since the snapshot stand and no reward is paid twice. A world saved before ADR 0023 recovers its journal suffix once; its first snapshot removes it.
Lease and storage failures fence the host. Object-store failures keep the last verified snapshot and the zone serving; the next snapshot retries an interval later.
`MMORPG_OPERATOR_DIR=DIRECTORY` gives either PostgreSQL mode an operator control (#1358, [ADR 0016](adr/0016-operator-visibility-and-administration.md)): `mmorpg-zone-host --operator DIRECTORY status | zone ZONE | character ID | audit [COUNT] | ledger | release CHARACTER ZONE EPOCH --actor NAME --reason TEXT | drain --actor NAME --reason TEXT` on the host's machine reads liveness, readiness, commit time, journal headroom, checkpoint age and failures, grant renewal, players and transfers, and makes the audited interventions ([runbook](DEPLOYMENT.md#operations-and-incidents)). The host logs `ops event=…` lines naming zone and epoch on recovery, checkpoint failure and recovery, storage stop, operator actions and its own start and stop.
Acknowledged economy depends on the designated standby's durable receipt and replay. Promotion must preserve that confirmed history and fence the former primary; automatic database failover is not implemented here.
The focused `persistence_host` test exercises a real WebTransport claim, complete host-process loss, journal recovery, reconnect and durable logout against PostgreSQL plus RustFS, without a GPU.

## PostgreSQL migration and TLS

Every PostgreSQL host (journals above, handoff hosts below) serves with logins that cannot change schemas (#1142). Migration is a separate step with its own login: `MMORPG_PERSISTENCE_MODE=migrate` with `MMORPG_MIGRATION_DATABASE_URL` applies every schema a host reads (zone directory, characters, journal) and exits. Run it before the first start and after updating the build. A serving host checks each schema's version and refuses to start on a mismatch, naming this step.

```sh
MMORPG_PERSISTENCE_MODE=migrate MMORPG_MIGRATION_DATABASE_URL=postgres://migrator@db/mmorpg?sslmode=verify-full \
  cargo run -p mmorpg-game-server --features postgres --locked --bin mmorpg-zone-host
```

The party and instance directories the handoff hosts share are one row each, read every poll without a lock and written only when they change (#1146). Their stored encoding names its format, later builds keep decoding older formats, and every write keeps the encoding it replaced. When a directory cannot be decoded, every host's party or instance requests fail with an error naming the directory, its revision and format, and no host overwrites it. A directory a newer build wrote needs that build; otherwise `MMORPG_PERSISTENCE_MODE=repair-directories` with `MMORPG_MIGRATION_DATABASE_URL` restores the previous encoding and exits, reporting each directory. Add `MMORPG_DIRECTORY_RESET=1` to empty a directory whose previous encoding does not decode either (its parties or runs are lost; characters of a lost run return at the public entrance).

Each connection string chooses TLS with libpq's `sslmode` (`mmorpg-postgres`, rustls; no OpenSSL library needed):

| `sslmode` | Connection |
| --- | --- |
| unset, `disable` | Plain, for local development |
| `allow`, `prefer` | TLS when the server offers it, plain otherwise |
| `require`, `verify-ca`, `verify-full` | TLS only |

TLS always verifies the server's certificate and host name, stricter than libpq's `require`, against the system's trusted authorities plus the PEM file `sslrootcert` names, for example `postgres://host@db/mmorpg?sslmode=verify-full&sslrootcert=/etc/mmorpg/db-ca.pem`. `scripts/smoke-handoff.py` runs this flow: migrate with the superuser, then serve over `verify-full` TLS with a login holding only the serving roles.

## Account hosts

An account host (#1354, [ADR 0017](adr/0017-account-authentication.md)) is the PostgreSQL durable host with an OpenID Connect issuer: players sign in, and each account plays only its own characters. Configure it with the PostgreSQL persistence variables above plus:

- `MMORPG_OIDC_ISSUER`: the issuer identifier exactly as its ID tokens carry it (`https://…`);
- `MMORPG_OIDC_AUDIENCE`: this world's client ID at that issuer; tokens for other clients or worlds are refused;
- `MMORPG_OIDC_JWKS_URI` (optional): the issuer's key set, otherwise read from its discovery document;
- `MMORPG_ALLOWED_ORIGINS`: the comma-separated browser origins the host serves (native clients send none).

Run the `migrate` step first: the account rosters are the character schema's migration 2. The host refuses to start with an issuer beside `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS`, `MMORPG_WORLD_INVITES`, a file or trusted-LAN handoff host, or a non-HTTPS issuer. With `MMORPG_ZONE_DATABASE_URL` set, `mmorpg-zone-host --account status | characters | revoke | block | unblock ISSUER SUBJECT` shows an account or refuses its credentials: `revoke` every one issued until now, `block` all of them until `unblock`.

On the desktop, set `MMORPG_OIDC_ISSUER` and `MMORPG_OIDC_AUDIENCE` to the registered HTTPS issuer and desktop client ID. Set `MMORPG_ACCOUNT_ORIGINS` to a comma-separated list of exact HTTPS origins for that world’s zone hosts and route directory, including nonstandard ports. The client asks the system browser to sign in before opening a zone connection. Register `http://127.0.0.1/` with dynamic ports. If the desktop registration requires its issued application secret, set `MMORPG_OIDC_DESKTOP_SECRET_FILE` to its local file. `MMORPG_ACCOUNT_TOKEN_FILE` still selects the file-based credential for externally managed sessions.

On Enter World choose a server-issued ID from **Account characters**, or create a character using the local slot’s class and body. The list includes committed level and appearance for each character. Cancel returns to the local roster. Each new zone session authenticates again. Desktop tools with `--class` can still automatically resume a slot’s previous character or adopt an unassigned match, and `--character-id` requests an explicit owned character.

## Trusted-LAN handoff hosts (#145)

Hosts of neighbouring logical zones hand characters to each other through seams and waystones when each runs the `postgres` build with `MMORPG_HANDOFF_DATABASE_URL`, one PostgreSQL database they share ([ADR 0007](adr/0007-seam-corridors-and-character-transfer.md#shared-control-plane-and-live-hosts-part-3b)). Migrate the database first ([below](#postgresql-migration-and-tls)); the host never changes schemas and refuses a database at another schema version. Its login needs only the `mmorpg_zone_coordinator` and `mmorpg_zone_journal` roles. It cannot be combined with `MMORPG_CHARACTER_DIR` or `MMORPG_RECOVERY_DIR`. The hosts are durable (#1139): each writes its zones' cold state (characters, handoffs, snapshot references) to the shared database and snapshots them in `MMORPG_CHECKPOINT_DIR` (one subdirectory per zone; S3 instead when `MMORPG_CHECKPOINT_S3_ENDPOINT` is set, as [below](#postgresql-journals-and-s3-checkpoints)), writes characters at logout, handoff and snapshot under its zone grant and recovers its zones from their last snapshot when it restarts; a transfer it was in when it stopped settles when the character is next claimed. Keep the checkpoint directory with the host: a zone cannot be recovered without it. Its zones stay loaded while it runs (no empty-zone suspension). Claims and the transfer link are unauthenticated and unencrypted: run the hosts and their transfer links on a private network only. A destination stages the pending transfer from the shared store, never the offered copy, and refuses and logs an offer that differs from it (#1143). Hosts on separate machines set `MMORPG_BIND_IP` to their LAN address, and their transfer links and zone routes to addresses the peers reach. Each host deletes handoff records settled (committed or aborted) more than a week ago, every ten minutes; until then a lost step of a settled transfer can be retried (#1146). A destination gives up an accepted arrival whose client has not claimed it within two minutes, once its source retired: it releases the character's lease, and the character logs in again normally where the transfer left it.

| Environment variable | Meaning | Default |
| --- | --- | --- |
| `MMORPG_HOST_ID` | This host's identity. A restart under the same ID takes back its own zone grants: at once after a graceful stop, otherwise once the previous grant has expired unrenewed (up to the grant lifetime). It refuses to start while another process with this ID keeps renewing (#1097) | required |
| `MMORPG_CONFIRM_SOURCE_STOPPED` | `1`: the operator vouches that this ID's previous process is stopped, so its unexpired grants are taken back without waiting | unset |
| `MMORPG_CHECKPOINT_DIR` | Where the zones' checkpoints live (#1139) | required unless `MMORPG_CHECKPOINT_S3_ENDPOINT` is set |
| `MMORPG_TRANSFER_LINK` | This host's transfer link address | `127.0.0.1:4500` |
| `MMORPG_ZONE_ROUTES` | `zone=host:port@session-route,…`: each peer zone's transfer link and the route its clients connect to | none |
| `MMORPG_GRANT_TTL_MS` | Zone grant lifetime; renewed every third. A host whose renewal fails, or goes unanswered for another third, stops serving | 30000 |
| `MMORPG_HANDOFF_TIMEOUT_MS` | Database statements and transfer link requests | 2000 |
| `MMORPG_DEPTHS_GRACE_MS` | How long an emptied Redbrand Depths run stays resumable (#404); add depths slot IDs (20000–20031) to `MMORPG_ZONE_IDS` and `MMORPG_ZONE_ROUTES` to host runs | 900000 |

For example, Seam Test West and East on one machine (certificates as for any host), after migrating:

```sh
MMORPG_PERSISTENCE_MODE=migrate MMORPG_MIGRATION_DATABASE_URL=postgres://migrator@… \
  cargo run -p mmorpg-game-server --features postgres --locked --bin mmorpg-zone-host
MMORPG_HANDOFF_DATABASE_URL=postgres://… MMORPG_HOST_ID=west MMORPG_ZONE_IDS=901 MMORPG_PORT=4433 \
  MMORPG_CHECKPOINT_DIR=/var/lib/mmorpg/west-checkpoints \
  MMORPG_STATUS_PORT=9101 MMORPG_TRANSFER_LINK=127.0.0.1:4501 \
  MMORPG_ZONE_ROUTES=902=127.0.0.1:4502@https://127.0.0.1:4434/game/matches/zone-902 \
  cargo run -p mmorpg-game-server --features postgres --locked --bin mmorpg-zone-host
MMORPG_HANDOFF_DATABASE_URL=postgres://… MMORPG_HOST_ID=east MMORPG_ZONE_IDS=902 MMORPG_PORT=4434 \
  MMORPG_CHECKPOINT_DIR=/var/lib/mmorpg/east-checkpoints \
  MMORPG_STATUS_PORT=9102 MMORPG_TRANSFER_LINK=127.0.0.1:4502 \
  MMORPG_ZONE_ROUTES=901=127.0.0.1:4501@https://127.0.0.1:4433/game/matches/zone-901 \
  cargo run -p mmorpg-game-server --features postgres --locked --bin mmorpg-zone-host
```

A departing session receives a redirect notice ([PROTOCOL.md](PROTOCOL.md#redirect-notice-145)). Both clients follow it: they connect to the destination's route, claim the same character there and draw the destination zone's scenery; the source's route and resume token are never used again ([ADR 0007](adr/0007-seam-corridors-and-character-transfer.md#client-cutover-part-3c)). Start the native client in a Seam Test zone with `--zone 901 --url https://127.0.0.1:4433/game/matches/zone-901`. `python3 scripts/smoke-handoff.py` runs the whole journey: PostgreSQL 17 in Docker, both hosts, and `mmorpg-client --autopilot` walking West → East through the seam and teleporting back by waystone. The focused `handoff_hosts` test runs both host processes against `MMORPG_CHARACTERS_POSTGRES_URL`: a walker crosses the seam and a traveller teleports by waystone, each continuing at the other host.

## Routed fleets (#1356)

A client of a routed fleet asks the route service where its character is authoritative and connects to that zone host directly ([ADR 0018](adr/0018-authorized-global-zone-routing.md)). A route exists only while the zone's placement, its current grant, the grant holder's publication and that host's heartbeat agree; otherwise the service refuses with a code the client asks again after (`relocating`, `host-unavailable`, …), never another host.

Each durable host (either PostgreSQL mode, not beside `MMORPG_WORLD_INVITES`) sets:

| Environment variable | Meaning | Default |
| --- | --- | --- |
| `MMORPG_PUBLIC_URL` | The `https://host:port` origin clients reach this host's WebTransport listener at; enables routing | unset |
| `MMORPG_HOST_HEARTBEAT_TTL_MS` | How long one heartbeat keeps the host's routes live; it beats every third | 15000 |

At start it claims the placement of each zone in `MMORPG_ZONE_IDS` (a zone placed on another host refuses the start), then registers, publishes each zone's route under its grant once serving, and withdraws them when it stops. Run the `migrate` step first: the routing tables are directory migration 8.

The route service is `mmorpg-zone-host --route-service` (`postgres` build):

| Environment variable | Meaning | Default |
| --- | --- | --- |
| `MMORPG_ROUTES_DATABASE_URL` | A login holding only `mmorpg_zone_routes` (read-only: grants, placements, routes, registrations, committed characters, account rosters) | required |
| `MMORPG_ROUTES_PORT`, `MMORPG_BIND_IP` | Where it serves HTTPS | 8443, loopback |
| `MMORPG_CERT_PEM`, `MMORPG_KEY_PEM` | Its TLS certificate and key | `cert.pem`, `key.pem` |
| `MMORPG_START_ZONE` | Where a character never saved starts: 1 Greyhaven, 2 Isendale. A zone host of the fleet must serve that zone (`MMORPG_ZONE_IDS=1,2` on one host, or `2` on another); it creates the character with that zone's content at its spawn. Existing characters stay where they were saved | 1 |
| `MMORPG_OIDC_ISSUER`, `MMORPG_OIDC_AUDIENCE`, `MMORPG_OIDC_JWKS_URI` | As on [account hosts](#account-hosts): only signed-in accounts get routes, for their own characters | unset: a trusted-LAN fleet, beyond loopback only with `MMORPG_ALLOW_UNAUTHENTICATED_CLAIMS=1` |

`POST /v1/route` with `{"character": "ID"}` (or `null` for the starting zone) and, on an account world, `Authorization: Bearer <ID token>` answers `{"zone", "url", "epoch", "host", "valid_until_ms"}` or `{"error", "retry", "message"}`.

The operator relocates a zone explicitly with the coordinator login (`MMORPG_COORDINATOR_DATABASE_URL`, or `MMORPG_HANDOFF_DATABASE_URL`): `mmorpg-zone-host --routes place ZONE NEW_HOST --from OLD_HOST --actor NAME --reason TEXT` (or `--unplaced`). The zone stays with its old host, unrouted, until that host stops (a graceful stop or the operator's drain); then start it on the new host, which takes the next epoch and recovers the zone from its journal and checkpoints, so both hosts need the same checkpoint store. `--routes list` shows the placements and `--routes route ZONE` how a zone resolves now.

The native client follows a route service with `mmorpg-client --directory https://routes:8443` instead of `--url`/`--zone`: it connects where the directory publishes the character (`--character-id`, the character chosen at Enter World, or the starting zone), takes each redirect's destination from the directory once the transfer reached it, and after a session it cannot resume rejoins the same character where the directory now publishes it. On an account world it signs in using the configured account origins and issuer, or the token file described above. `--certificate` pins the route service's certificate too. `python3 scripts/smoke-handoff.py --routed` runs the autopilot through the route service; the focused `zone_routing` test covers initial join, a seam crossing, host loss and restart, an explicit relocation, a waystone teleport and the refused requests against two real hosts.

### Client Settings and character controls

The **Settings** button (beside Enter World on character selection, bottom right in
the world) opens a modal on character selection
and in the world. Field of view, look sensitivity, vertical look inversion and
reduced motion use the same versioned catalog as the browser. Changes apply
immediately and save a local delta-only User snapshot; save failures remain
visible. Settings blocks local gameplay input while the online zone continues.

**Graphics quality (#1383).** Settings → Graphics has the shared `graphics.quality`
preset (`auto`, low, medium, high) and `graphics.render_scale`. Both clients read one
table, `content/settings/graphics-quality.json`, through `mmorpg_presentation::quality`.
`auto` is the adapter's suggestion: wgpu's device type (discrete `high`, integrated
`medium`, a CPU rasteriser `low`), or its name where the type says nothing. A preset
sets render-engine's shadow profile (`render_engine::quality`, render-engine #202:
smaller maps, fewer cascades, far cascades redrawn less often), the nature and placed
kits' level-of-detail bias (`Lods::update`; it picks coarser levels nearer the camera
and never hides a placement), the ambient creatures (none at `low`), the campfire smoke
and mist and the ambient life (off at `low`; combat impacts always burst), render-engine's
screen-space ambient occlusion (`Medium` on high, `Low` on medium, since render-engine
#287 keeps its pipeline across render-scale rebuilds: no stall measured, #1705; from the main
pass's depth instead of its own prepass, `AmbientOcclusionDepth::MainPass`, render-engine #302,
#1731) and
`Bloom::EMISSIVE` (high and medium) (#1698), and the render scale when that
setting is left to the preset (75 % at `low`). The device asks for render-engine's
`renderer_limits` and, where the adapter has them, `RG11B10UFLOAT_RENDERABLE` and
`TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`; a device without the occlusion's five storage
textures draws without it. At every preset the fog's sun inscattering follows
`lighting::sun_glow` (a warm haze towards the sun, strongest at golden hour).
`graphics.anti_aliasing` (#1791, shared with the WebGPU world) is the player's, not a
preset's: 4× MSAA by default, or render-engine's temporal anti-aliasing (render-engine #366)
with MSAA off, as Bevy runs it. TAA stops leaf cards, grass and cross-fading levels shimmering
in motion at about MSAA's cost (−0.8 to +0.7 ms GPU at 1080p), but a first launch compiles its
pipelines for 2.3–3.6 s more ([review](reviews/render-engine-bump/README.md)), so it stays
opt-in until render-engine#371. Each listed draw that moves (figures, mounts, projectiles,
effects) hands TAA its model the frame before (one that jumps more than 8 m counts as standing
still), and a camera that jumps more than 25 m starts TAA's history over.

**Grass (#1760).** Greyhaven's meadows are render-engine's procedural grass field
(render-engine#298): `mmorpg_presentation::grass::FieldStream` keeps a tile of heights and four
species' coverage per terrain tile within 136 m of the eye (`WorldFrame::grass`), and the frame
renderer holds each as a render-engine grass tile while it is listed, its cells split along the
terrain's own diagonal (`TileSplit::AntiDiagonal`), with Greyhaven's species
(`grass::SPECIES`) and the preset's view (`grass`: render-engine's `GrassView` of that name; on
the WebGPU page the World detail setting's). Its placement and blade pipelines compile with the
zone's other pipelines in the kit warm-up (#1758, `Warmup::grass`), in the background in the browser. The meadow kit's grass cards are no longer drawn; see
[Grass and houses](GREYHAVEN_REGION.md#grass-and-houses).

**Foliage and grade (#1705).** The nature library's plants (`mmorpg_presentation::foliage`:
the nature bundle's trees and bushes and the meadow kit's flower cards) draw
with render-engine's foliage features per preset: wind on every preset (the whole plant
bends from its origin by a height ramp, or by the kit's `COLOR_1` weights where an entry
has them, asset-tooling#974's convention; bark bends without fluttering), alpha-to-coverage
edges on medium and high, backlit leaves (`Translucency`) on high (trees and bushes only:
on grass it cost 2–3 ms in the Wolfrun ruins), and back faces keeping
the authored normal (`BackFaceNormals::Keep`) on leaf cards whose normals are bent. The
viewport's wind follows `foliage::wind_at` on the zone clock (freshest at 15:00, near calm
before dawn) and the weather (below). Greyhaven's colour grade
(`mmorpg_presentation::grading`, emerald by day, amber through dusk, cool at night, warmer (and by
day darker) in the Wolfrun ruins' precinct, none in caves and buildings) is set on the
viewport every frame with Bevy's deband dither. A tree, rock or kit level cross-fading into
the next draws its one mesh and material with render-engine's per-instance dither fade, and
a placement's colour variation (#1675) is its instance tint, so a part uploads one mesh and
one material instead of three meshes and eleven materials. The static water batch stays
retained like every other batch (render-engine #271 finds its reflection planes among
retained instances).

**Ground mist, light shafts and reflection levels (#1713).** `mmorpg_presentation::mist` reads
the authored mist in `content/greyhaven/mist.json` (the Wolfrun ruins, Stillwater Lake and Greyhaven Outpost, #1737) and,
like the ambient life, draws an area's volumes while the camera is within its reach, faded out
over the outer metres; there is no zone-wide fog layer. The frame renderer hands them to
render-engine's height fog (`Viewport::set_height_fog`, render-engine #295) in the distance fog's
colour at the hour (the Outpost grade's included), lifted towards a pale green-grey by day, with
the area's own sun glow, stronger than the distance fog's. The preset's `lightShafts` marches that
glow through the sun's shadow cascades (`Viewport::set_light_shafts`, #296): off on low, half
resolution on medium and high (#1719: high's full resolution looked the same at 0.5 ms more),
where the device can. The water reflections draw nature one
level coarser than the camera (render-engine #297, `WaterReflections::lod_bias` 1): `NatureGpu`
links each tree and rock level's parts to the next level's by index where they share a material,
drops a part the coarser level lacks and leaves an impostor's atlas unlinked. Every mist volume
costs every lit fragment in view, so an area keeps few (a hard-faced box costs one slab test, a
soft one two, a sunk sphere less). `outpost_frame_time` takes `MMORPG_PROFILE_REVIEW_POSES` (named
review poses at their hours); `MMORPG_PROFILE_VARIANTS="before:phase3=off;after:"` times each view
without these effects, then with them (`docs/reviews/ruins-atmosphere/`).
`MMORPG_PROFILE_VARIANTS=<name>:<knob>,…;<name>:…` (#1719) times each view once per variant as
`<view>@<name>` in the same process, through the frame renderer's review knobs: `nograss` leaves
out the grass field and the meadow kit's flower cards (review only, no player setting), `floors=<four
digits>` the coarsest level settled nature casts per sun cascade, `shafts=off|half|full`,
`ssao=off|low|medium|high`, `refl=<scale>/<planes>/<level bias>`, `backlight=off` and
`phase3=off`, and for an area's art pass before it (#1750) `hide=<x0>/<z0>/<x1>/<z1>` (the
meadow and old-growth kits' placements in that rectangle, metres, left out), `mist=<path>` (that
`mist.json`'s mist instead) and `animals=off` (no ambient animals); an empty variant is the
shipped frame. Settled trees, rocks and ruins cast their
drawn level into the nearest sun cascade and their second level (a tree's bark and opaque canopy
core, no leaf cards) into the others (`SHADOW_LEVEL_FLOORS`, #1709, #1719).

**Art-direction looks (#1722, #1727).** `mmorpg_presentation::look` reads whole-frame presets
from `content/greyhaven/looks/`: tone mapping, an exposure offset, the grade at day, golden hour
and night, scales and tints of the sun, sky, bounce and moon, of the distance fog, the mist and
their sun glow, bloom terms, the occlusion's reach and colour shifts of the nature library's
leaves, wood and rock and of the ground, over Greyhaven's hour curves. Greyhaven's own look is
`greyhaven.json` (`Look::greyhaven`, half painterly, half grounded; [`ART_DIRECTION.md`](ART_DIRECTION.md)):
the frame renderer draws it on every preset, natively and on the WebGPU page, and `mmorpg-wasm`'s
`sceneLight`, `plantFoliage` and `lookMaterials` give the WebGL 2 page the same light, fog, mist,
grade, backlight and colour shifts. `MMORPG_LOOK=<name>` (`painterly`, `grounded`, `storybook`,
`blend-painterly`, `blend-grounded`, or `base`, the look before #1727) draws a review look instead
in the native client; it is never a setting. `outpost_frame_time` takes
`MMORPG_PROFILE_LOOKS=default,base,painterly,...` to time and shoot each view under each look in
one process, reading the files at run time so they can be tuned between runs
(`docs/reviews/art-direction/`).

**Weather (#1306).** `mmorpg_presentation::weather` reads Greyhaven's weather from the zone's
clock and the timetable in `content/greyhaven/weather.json` (six repeating days; a zone hour is
five minutes), so every client shows the same weather without the server knowing of it. It
changes the distance fog, the exposure, the moon, the foliage's wind and the grade, closes the
sky with render-engine's cloud shadows under a grey dome (`FrameRenderer::push_dome`), and drives
the shared `weather-effects` kit (`kit-effects`; pinned in `assets/kits/weather-effects.pin.json`) round the camera
(`weather::Fall`): rain that splashes along the drawn ground, fog wisps, blown leaves and, in a
storm, one stroke of lightning in sixteen seconds that flares at most twice. Reduced motion keeps
the sky, stepped by the hour, and drops what falls and the lightning. Every preset draws the
weather; `cosmetic_particles` thins it. Snow, hail and dust are in the kit, but Greyhaven's
timetable has none. The kit's particles know no roof: nothing falls while the viewer is
indoors, and seen from outside it falls through eaves. Wet ground, rings on water and sound are
not there. A review pose may name a `weather` and the `clock` of its lightning
(`review_pose_shots`, [pictures](reviews/weather/native.jpg)); in the browser
`__valeDebug.setWeather("rain.heavy")` does the same on WebGL 2 and WebGPU. At the Outpost hub on
an RTX 3060 Ti (1920×1080, high) the median GPU frame is 10.0 ms clear, 11.5 in heavy rain, 12.0
in fog, 12.5 with blown leaves and 13.1 in a storm (`outpost_frame_time` with `weather=<name>` in
a view; the desktop and a headless browser shared the GPU).

**Ambient life (#1698).** `mmorpg_presentation::ambient_life` derives sites from the placed
woods (40 m cells: dust and fireflies where at least eight trees stand, leaves under four
broadleaves, butterflies in clearings and at the wood's edge) and the still water
(fireflies), plus the authored sites in `content/greyhaven/ambient-life.json`; area art adds
its own sites there (the Wolfrun ruins' glade, #1693; Greyhaven Outpost's market, yards and brook, #1737; Stillwater Lake's banks and reed beds, #1750). The twelve nearest sites within 60 m run one cosmetic render-engine
emitter each (chosen again after 4 m), spawning in their kind's hours of the zone clock:
fireflies 18.6–5.5 h (HDR colour, so they bloom), butterflies 7–18.2 h, dust 6.5–19 h and leaves
6–20 h; butterflies, dust and leaves are shaded by the scene's lights (diffuse, #1759). The quality profile's
`cosmetic_particles` thins them (half on medium). The WebGL 2 page runs the same sites and
emitter descriptions on three-lighting's CPU emitters, which light them the same way. `scale_auto` runs render-engine's
`RenderScaleController` on its `GpuFrameTimer`; without timestamp queries it holds
100 %. High draws what the client drew before. Collision, targeting, authoritative
visibility and gameplay cues are the same at every preset. `outpost_frame_time` takes
`MMORPG_PROFILE_QUALITY=<low|medium|high>`, and with `MMORPG_PROFILE_SHOTS` its shots
come from the timed renderer at that preset.

Select a roster character to edit its Controls. Keyboard recording (including
modifiers), mouse buttons and controller buttons/stick directions share one
`input-bindings` profile for that stable character identity. A new conflict must
receive an explicit offered repair before it changes saved/runtime controls.
Closing Settings or losing focus cancels unconfirmed recording. Profiles are
local files beneath the configuration directory's `bindings/`, separate from
ordinary Settings snapshots and authoritative character progression.

A focused offscreen view uses the existing native renderer test:

```sh
MMORPG_NATIVE_SETTINGS_EVIDENCE=1 MMORPG_SMOKE_FRAME_DIR=target/settings-frames \
cargo test -p mmorpg-client --locked --lib the_egui_interface_paints_over_the_native_world -- --ignored --nocapture
```

It emits `settings.ppm`; this demonstrates rendering, not OS focus or hardware
input. `MMORPG_NATIVE_RESET_EVIDENCE=menu` (or `confirm`) instead emits the game menu with
Reset Character (`reset-menu.ppm`) or its confirmation (`reset-confirm.ppm`, #1525). Settings uses `content/settings/catalog.json` for platform applicability,
category order, translated labels and canonical presentation metadata. Global
search finds preferences across categories; category/global reset requires
confirmation and preserves dormant imported entries. The current catalog exposes
only real Immediate preferences; it adds no speculative restart/reconnect or
renderer-quality controls.

Expand **User preferences file** to export to a filesystem path or preview an
import. **Replace User preferences** replaces only User overrides after a
successful atomic save; character bindings remain intact.
The browser exposes the same schema-v2 file through download/upload. Both clients
retain same-scope entries for other platforms without applying or exposing them.

The native snapshot file is `settings.user.json` beneath
the local configuration directory. Bindings remain separate portable
`input-bindings` profiles keyed by the stable roster identity. There is no cloud
sync or server preference authority.

Terrain tiles (#526, `mmorpg_presentation::tiles`): the terrain grid is cut into 128 m tiles (64 m tiles drew twice the draws). A tile draws its near level (the textured ground layers of #525 over its cells, built on demand) within 160 m of the camera once resident, else its far level (the relief every 8 m, with gentle ground, roads, the plaza and fields baked into vertex colours and drawn as matte as the textured ground (#870), while steep faces retain rock colour/roughness detail without the near normal/occlusion maps); far levels draw merged into the largest 512 m or 256 m chunk that holds no near tile. Skirts hang below every tile edge, as deep as the coarse edge strays from the fine one, so a near tile beside a far one shows no crack. The shared `Streamer` builds near levels within 208 m, nearest first and two per frame (every wanted one on the first frame), and evicts them beyond 256 m; tiles holding a terrain hole always draw near. Steep ground (#1195) turns to rock by its slope over about twelve metres, broken up by broad seeded noise, and both levels shade with normals smoothed over the neighbouring samples, so a steep slope shows neither four-metre bands nor staircase edges; a far face takes the textured rock only where the near rock covers it fully (or it is sheer), and elsewhere its edge is the baked colours' soft blend. The native client also streams the static scenery groups: a group is lowered when first shown and dropped 64 m past its cull distance, so the renderer frees its meshes. The browser draws each ground material as one `BatchedMesh` (`web/src/world/ground.ts`) that draws all its shown tiles in every view: culling it per view re-uploaded its draw list in each sun cascade and stalled the GPU. The browser streams the static groups (#526) through the same `Streamer` over `Group::site`: a group is built within 40 m of its class's reach (eight per frame, nearest first; groups within 72 m on the first frame) and dropped 64 m past it, and a drawn kit's fallback is dropped; `WorldView.load` no longer builds any of this: idle time once Enter World is available (#855, so the seconds-long build never delays the character or entry art) or the first frame does, so entry waits only for what surrounds the character. The player figure starts downloading as soon as the WASM module is ready, beside the world build. A module worker (`web/src/world/derived-world.worker.ts`, #855) instantiates the page's compiled WASM module a second time and derives the terrain grids, the scenery export and the static scene there, after reserving its whole heap in one memory grow (`reserveDerivationHeap`: the allocator otherwise grows the memory thousands of times, each a call into the engine); the page seeds the grids and the scene into its own instance (`seedTerrainGrids`, `seedStaticScene`) and decodes the scenery export's parts as the worker read them from its `SceneryExport` handle (metadata JSON and transferred typed arrays, #1085), so the same build produces identical values. Its static scene arrives as the encoded layout and buffers plus `StaticScene::skeleton` (prefix, group bounds and cull classes, animated motions and the terrain's overlay weights, each layer one little-endian byte string; the geometry itself is ~190 MB of f64 data, too large to ship), from which the page rebuilds a scene without draws and only its terrain tiles, without their far levels: the worker packs every tile's far level after the scene (`terrainFarLevels`, ~31 MB of floats, transferred) and the page seeds them (`seedTerrainFarLevels`, checked against the scene's prefix), so its terrain stream hands them out instead of building them, and the page never merges the far chunks it does not draw. The worker first sends the zone content's costliest base parts, the terrain heights, the dressed colliders and the solid dressing (`LocalZone.hostedContentSeed`); the page seeds them (`seedHostedContent`, validated as when built) and builds only the rest of the content. The static layout crosses as UTF-8 bytes (`staticSceneLayout`), so the page copies it in without encoding a 20 MB string. The page still builds the presentation scenery and the terrain tiles on its own thread, since its per-frame calls use them; without workers, or when the worker fails, the page derives everything as before. The terrain grids and the content's base parts (~3 MB), the slowest compact derived data, are kept per WASM release in Cache Storage (`web/src/asset-cache/derived.ts`), read beside the module's download; a repeat visit seeds both the page and the worker from them, so the worker starts on the scenery at once. A cold, cleared or damaged cache derives them again. Once Enter World is available, the page also prepares the local zone's terrain heightfield in an idle moment (`LocalZone.prepareHostedPhysics`), so joining reuses it. The distant ranges are shaded by their relief: a baked hillshade, lighter ridges and darker gullies, rock strata, grass on gentle low slopes and snow by altitude where it is not too steep, on softened facets.
