# Headless scenarios

> **Interactive review scenarios (#371)** are a separate, manual tool: open the browser game with `?scenario=ogre-combat&seed=7` (local: `cd web && bun run dev`, then `http://localhost:5173/mmorpg/?scenario=ogre-combat&seed=7`; or the same query on GitHub Pages). It skips character selection and drops a level 5 Warden 15 m from the Southmeadow Hill Ogre in a fresh local world; **Reset scenario** or F9 restarts it from the same seed, and nothing is saved. Scenarios are defined in `crates/mmorpg-local-host/src/scenario.rs`; the badge in the top bar names scenario, seed and content revision for bug reports.
>
> **Village errands** · Open `?scenario=village-errands&seed=0&renderer=webgl2&debug`. Fisher Ada and Porter Ben leave their Greyhaven Outpost posts after three and six seconds. Only the review scenario brings their departures forward. Press F9 to replay the start. Press F10 to compare the animated joints (amber) with the local zone’s hurt volumes (teal). NPCs remain friendly. The measured locomotion covers standing and travelling residents with routines. A carried item or job can still move a hand away from the neutral locomotion sample. The overlay never supplies contact data to the zone.
>
> The [WebGL starter packs](../web/scripts/starter-clips.ts) are built by Vite from the four fetched humanoid releases. The [shared clip list](../web/src/world/units/clip-families.ts) keeps twelve clips available at startup, including both fallback poses and the two common hand grips. The rest of the original base family loads together on first use. Other families such as chores and social gestures retain their own files. To move a clip between startup and deferred loading, change the list and rebuild. Native and WebGPU keep the published packs. When adding a carry clip, check which joints it actually animates. A clip with no pelvis or leg tracks needs the locomotion layer underneath it.

> **Action Lab (#381)** is the scenario `?scenario=action-lab&class=warden&level=6&gear=standard&resource=60` (optional `weapon=<main-hand item id>`, `seed=<n>`): a configured ephemeral character of any implemented class at the Wolfrun Woods pack, with a dock showing the statechart, a tick timeline and an inspector read from `mmorpg-core`'s `action_inspection`/`arbitrate_input`. F7 pauses, F8 steps one tick, the slider/tick field/timeline scrub the last 30 s of recorded ticks; presets and *Apply & reset* restart it with another validated setup (`crates/mmorpg-local-host/src/action_lab.rs`, `web/src/world/action-lab.ts`).
>
> **Experiments (#382)** in the same dock: the arena records every command since its fresh start with the tick it was applied at. *Save recording* keeps it as a named scenario (setup, seed, content revision, protocol ID, command-wire bytes, the rules' identity and the final canonical digest), whose commands can be moved, copied or removed tick by tick. Two configurations A and B are the core `ActionGraph` as JSON (`actionLabBaseline()`), edited field by field (edge windows, priority, conditions, effects and their magnitudes, precision windows, window modifiers, class rule and recovery overrides) and validated by `ActionGraph::validate`; their identity is a hash of the rules. *Replay A/B* replays the scenario in the arena; *Compare* runs it headless under both through the ordinary local host and shows outcome totals, input-to-effect delays, refusals, the first tick whose canonical snapshot differs and the differing ticks. Experiments run only in fresh, unsaved lab worlds (`ZoneSimulation::set_action_graph`); scenarios and configurations are saved in this browser or exported/imported as JSON, and never change production rules (`crates/mmorpg-local-host/src/lab_experiment.rs`, `web/src/world/lab-experiment*.ts`).
>
> **Traversal and momentum (#413)**: the movement region (airborne, then landing recovery) runs for every class, and the dock shows the running movement, where it comes from and the body's speed. A configuration can author **movement per action phase** (steering %, kept momentum %, an acceleration limit in cm/s²; Physics Engine resolves contacts), add **landing edges** (`LandingToMelee`, `LandingToShieldBash`, `LandingToAbility`, anchored at touchdown, ending the landing recovery) and **impulse** effects. *Traversal sample* sets momentum through the air, slowed landings and a Warden's aerial hit landing into an early Heroic Strike or Shield Bash; compare it with production on a recorded run → jump → aerial attack → landing → follow-up. Replays and comparisons report each tick's position and speed.
>
> **Diagnostics and promotion (#383).** Every replay also reports explained findings read off the authoritative ticks: transitions never eligible in the scenario (or not exercised), buffered inputs lost before their edge opened, input-to-action lag above 100 ms, usable candidates outranked in arbitration, cast-cancel loops, and (A→B) combos that succeeded under A and fail under B. Each finding traces the active region state, pending commands, the edge's status and eligible window, its anchor tick's events, the observed arbitration and the first diverging tick; they are diagnostics, never a ranking. *Save version* keeps validated rules as the next numbered version of their name. *Promote* requires explicitly choosing a saved version, shows its rule changes against production and exports a promotion request with the current scenario as evidence. In a checkout, `cargo run -p mmorpg-wasm --locked --example action-lab -- promote <file>` refuses a request made against other production rules, replays the evidence under production and the candidate, regenerates `crates/mmorpg-core/src/action/baseline.rs`, writes a record (previous and promoted rules plus scenario) under `crates/mmorpg-wasm/promotions/` and a PR description under `target/action-lab/`, and prints the branch/commit/`gh pr create` steps. It never commits or pushes; production rules change only when that PR merges, and importing a record into the lab compares (or rolls back to) the previous rules (`crates/mmorpg-local-host/src/lab_diagnostics.rs`, `lab_promotion.rs`, `crates/mmorpg-wasm/examples/action-lab.rs`).
>
> **Combat sandbox (#1783).** In the Greyhaven Outpost training yard, the training panel's *Enter the sandbox* takes the character alone onto a private walled floor; its spawn panel adds creature groups (template, level, count, distance and bearing from the start), sets a sparring partner (class, level, gear, `idle` or `spar`), resets the same fight, clears, refills and leaves. Units draw as stick figures (their hurt capsules) unless the panel's toggle is off. Fights there follow Greyhaven's shipped strikes, creature abilities, shields, movement feel and combat feel (queue window, aim magnetism, reach tolerance; #1840), which the F6 feel panel retunes live. A recording of older sandbox content no longer replays. Nothing in it grants experience, loot or quest progress, and leaving restores the character that entered. `?scenario=sandbox-boars` (three Young Boars 8 m ahead) and `?scenario=sandbox-spar` (a sparring Warden 5 m ahead) start inside it (`crates/mmorpg-core/src/sandbox.rs`, `crates/mmorpg-local-host/src/sandbox.rs`, `web/src/world/sandbox-panel.ts`). Browser local host only for now.
>
> **Fresh fighting rules (#1897, #1904, #1908).** The sandbox panel's *New fighting rules* plays the fight by the fresh rules (Atlas 5.2.i1896): left mouse is the weapon's chain, right mouse charges, Shift rolls, Space jumps and R, F, E, Q are the four class slots; nothing is selected, and a placed slot shows its ring while its key is held. A fighter fights with what it has equipped (Atlas 5.2.i1908): the panel's *Weapon* picker equips a catalog item that has fight moves and its *Shield* picker a shield or none beside it, each starting the fight again with the items in hand (the fight's `mainHand` and `offHand`); the keys 1 to 9 and 0 equip one of ten starter-grade kits (sword and shield, bow, staff, wand, pair of daggers, two-handed sword, pair of axes, sword alone, one dagger, mace). Hands that hold nothing with moves, empty or a spear, begin no move and say so. Such a fighter is drawn only from the zone's own skeleton (`LocalZone.fightSkeletons`, `web/src/world/fresh-fighters.ts`): capsule limbs, the weapon on the line it strikes with and a ribbon along the path its cut swept, with or without the *Stick figures* toggle; creatures keep their art or their stick figures. A character's first fight of a sandbox visit plays by them. The review scenarios `fresh-warden`, `fresh-ranger` and `fresh-arcanist` start a level 6 character of that class with its starter weapon (sword and buckler, bow, wand) in such a fight against three wolves, two bandits and a brute. The rules and their tables: `crates/mmorpg-core/src/fight.rs`, `content/fight/`.

> **Sword vs wolf.** Open `?scenario=fresh-warden&seed=0&renderer=webgl2` and choose *Sword vs wolf* in the sandbox. This equips a sword and buckler and spawns one Timber Wolf three metres away. Face it and hold the left mouse button for the three cuts or tap to recover after one. *Stick figures* shows the combat lines. Clear *Original sword and wolf animations* to compare the previous motion and contact rules.
>
> Use *Combat geometry* on the recording bar to show joint lines and hurt capsules over the models during combat or playback. Cyan marks the player, green the foe, yellow the swept attack and red the active biting capsule. Choose *Play back*, pause with Space, then step with comma and period. The checkbox preserves the current tick and camera. A recording made under the previous authored rules needs the previous build because the sampled skeleton changes the sandbox content fingerprint.
>
> **Bots in a fresh fight (#1906).** Under the new rules a sparring partner fights through the bot brain (`mmorpg-fight-bot`, the one the headless [fight lab](#fight-lab-1906) uses): the panel's *Sparring partner* section picks the items in its hands (*Main hand*, *Off hand*: what it fights with, #1908) and its *Skill* (novice, average, expert). *A bot plays my fighter* hands the viewer's own fighter to a bot of *Its skill*, so two bots can be watched; the player's movement and fighting are dropped meanwhile, the weapon picker still arms the fighter, and the camera stays the player's. To watch two bots: open `?scenario=fresh-warden`, *Clear all*, tick *A bot plays my fighter*, choose the partner's class, main hand and skill, set *Behaviour* to `spar` and press *Set partner*.
>
> **Sandbox playback (#1784).** Every sandbox fight is recorded. The bar at the top (*● Recording this fight*) opens it, the previous fight, a saved one or a loaded file for playback: the live world holds still while the timeline plays and pauses (Space), steps a tick (`,` `.`, backwards too), jumps between markers (`[` `]` or a click on the timeline), plays at 0.1×–2×, and frees the camera (orbit a unit, detached and flown with WASD, top-down). The stick figures and `?hitboxes` draw the played tick. A tick that no longer reproduces the recording stops playback before it with the reason. *Save* keeps it in the browser, *Export* downloads it, *Back to live* fights on (`crates/mmorpg-local-host/src/sandbox_recording.rs`, `web/src/world/sandbox-timeline.ts`).
>
> **Sandbox analysis (#1785).** While a fight plays back, a click on a timeline marker, or on a marker under the bar (*… — why?*), asks the zone why: the replay runs that tick again with the zone's decision log on and the inspector lists what each rule weighed (the blade's frames and each body it tested, a creature's blow ball against the target's volumes, the hit table's roll and every factor, a guard's lane and arc, a roll's invulnerable window, a combo's condition and payoff, what absorbs took and what was dealt), while the overlay draws the slash, the bodies and the ball it tested. *Summary* adds up the recording: time to kill, damage dealt and taken by source, downtime, deaths. *Compare with* lines up the previous fight, a saved one or a file on the same timeline: its markers on a second lane, its units as grey ghosts at the same ticks from its start, and where the inputs, the zone and the events part (`crates/mmorpg-core/src/explain.rs`, `crates/mmorpg-local-host/src/sandbox_analysis.rs`, `web/src/world/sandbox-analysis.ts`).
>
> **Swimming (#413)**: a living player in deep water runs the `Swim` action in the movement region. A configuration can author its movement and rules that **refuse** an attack in water (the zone answers *You can't do that while swimming*) or **hold** it until the swimmer is ashore; the inspector shows the rule and "while swimming" instead of a release tick. *Swimming sample* refuses melee and Shield Bash, holds other abilities and makes the swim glide (full momentum, 4 m/s²); swim into Stillwater Lake, east of the lab spot, to try it. Production authors no water rule.
>
> **Authored actions (#414)**: a configuration can compose **new experimental actions** (`authored`) from existing primitives: a class, a trigger (Warden melee, Shield Bash or another class ability, optionally one ability) in a context (`Direct`, `Airborne` for jump + attack, `Moving(Any|Forward|Backward|Sideways)` for direction + action; more specific wins), timed startup/active/recovery phases with bounded movement, effects on the use (impulse, recovery, refund, waived global cooldown) and outgoing `Authored(n)` edges anchored at the use's impact. The startup holds the input; the active phase resolves it through its ordinary rules (eligibility, cost, cooldowns, hit); other offense inputs wait until the action ends unless an edge out of it is open. Validation names the unsupported primitive or conflict (`BadAuthored(slot, Input)`, `ConflictingTrigger`, `OutlastsSource`, …), and the dock lists each authored action with its trigger and why the current state accepts or refuses it. *+ Sliding slash* adds a sample: forward + Heroic Strike winds up 100 ms, slides 300 ms on its momentum with a forward launch, recovers 200 ms and may follow into Shield Bash. Authored actions ride along in saved versions and promotion requests; production loads one only after a promoted, reviewed PR regenerates `baseline.rs` (`AUTHORED_ACTIONS`).
>
> **Held, chorded and timed inputs (#414)**: a trigger has a `gesture` (absent for the press): `Charge` (hold to charge, release after `minMs` to fire with the action's effects, a full startup fires by itself, an earlier release is the plain use, a retired hold never acts) or `Chord` (pressed while `Guard` or another `Input(..)` is held). It may also be a timed follow-up (`follows`) of another authored action: it counts only `openAfterMs`…+`actionableMs` after that action's use, a press up to `bufferMs` before the opening waits (reaching back into the source's startup), an earlier press loses the follow-up, and a late input keeps the #415 grace. The browser sends each ability slot's release through `input-bindings` (`ReleaseAbility`); the zone reads holds in arrival ticks. *+ Charged bash* adds a sample: hold Shield Bash 200 ms and release to lunge, or after *+ Sliding slash*, the slash's buffered follow-up.

`mmorpg-scenarios` runs scripted multiplayer and control-plane scenarios without a GPU, network, wall clock or randomness. Use it to check server-side behavior that `scripts/smoke-native.py` can only reach through a GPU window.

```sh
cargo run -p mmorpg-scenarios --locked -- bots crates/mmorpg-scenarios/scenarios/bots/*.toml
cargo run -p mmorpg-scenarios --locked -- control-plane --json crates/mmorpg-scenarios/scenarios/control-plane/*.toml
```

Output is one digest line per event, ending with `PASS <name> …` or `FAIL <name> …` per file. `--json` prints the same lines as compact JSON objects with sorted keys, a `schema` (`mmorpg.bot-scenario/v1` or `mmorpg.control-plane-scenario/v1`) and a `type` (`scenario`, `step`, `tick`, `expect`, `error`, `result`). Exit status is 0 when every scenario passes, 1 when any fails and 2 for usage, file or format errors.

The runners own no rules. They drive the existing authorities and compare what those decide with the scenario's expectations.

| Runner | Drives | Checks |
| --- | --- | --- |
| `bots` | `build_zone_host` → `game-server` `MatchHost`/`MatchRuntime` → `ZoneGameServerAdapter` → `mmorpg-core` physics, interest, combat and creature AI | Step outcomes and decoded player-scoped snapshots |
| `control-plane` | `HostRegistry`, `ZoneDirectory`, `HandoffRegistry`, and `FencedZoneRuntime` for writes | Step outcomes and distributed-world invariants after every step |

## Bot scenarios

A bot scenario advances one zone hosted with the shared Greyhaven Vale content, including its creatures and NPCs; bots spawn on the hub plaza (slot 0 at (−1550, 1250), then 100 units apart along +X). Ticks are stepped explicitly with `MatchRuntime::advance_tick`. Each bot's snapshot bytes come from `MatchRuntime::snapshot_for` and are decoded with `mmorpg_protocol::decode_snapshot`; a snapshot for another zone, tick or viewer is an error. Reconnect tokens are deterministic per bot.
A bot with `returning_class` joins with a level-one character record holding the techniques its class knew before trainer lessons. The class-abilities scenario uses this for its Warden and admits the record through the zone host.


```toml
name = "two-bots-move"      # [A-Za-z0-9_-]
zone = 1
ticks = 10                  # observations exist for ticks 1..=10
reconnect_grace_ticks = 120 # optional, default 120
digest_interval = 1         # optional; eventful ticks always print

[[bots]]
name = "alice"

[[steps]]                   # applied at `tick`, before it advances to tick + 1
tick = 0
bot = "alice"
action = "join"             # join | move | jump | select_target | swing | release_spirit | move_item | loot | guard
                            # | quest_action | sheathe | reset_character | disconnect | reconnect (and the vocabularies below)

[[steps]]
tick = 0
bot = "alice"
action = "move"
forward = 1                 # move requires forward, strafe (i8; the zone accepts -1..=1)
strafe = 0
facing = 16384              # and facing (u16 yaw, 65536 per turn; 0 faces +Z, 16384 faces +X),
                            # or entity = "creature:108" to turn toward that unit (#517)

[[steps]]
tick = 30
bot = "alice"
action = "swing"             # one weapon swing (#517) toward facing, or aimed at entity
entity = "creature:108"     # from the bot's latest view (its own facing while either is out of view)
until = 600                 # optional, with every: the step repeats every `every` ticks below `until`
every = 30
seq = 5                     # optional (commands); default is the bot's next sequence
connection_epoch = 1        # optional (commands); default is the bot's current epoch
expect = "applied"          # optional; default is the action's success tag

[[steps]]
tick = 1
bot = "alice"
action = "select_target"
entity = "creature:108"     # select_target only: none | bot:<name> | creature:<id> | npc:<id>

[[steps]]
tick = 2
bot = "alice"
action = "guard"
lane = "middle"             # guard only: high | middle | low | none (lowers it); the zone decides what it blocks

[[expect]]                  # checked against the snapshot decoded at `tick`
kind = "sees"               # sees | not_sees | position | acknowledged | identity | visible_count | area
                            # | health | target | event | unit | inventory | copper | loot
bot = "alice"
target = "bob"
tick = 1                    # or by_tick = N (sees, event and unit), optionally with from_tick
```

Step outcome tags are `joined`, `applied`, `ignored_stale`, `disconnected`, `resumed`, and `rejected:<kind>`. Rejection kinds come from `game-server`: `invalid_sequence`, `stale_connection`, `simulation`, `unknown_token`, `already_connected`, `reconnect_expired`, and others. The runner adds `no_session` and `not_connected`. A step whose outcome differs from its `expect` fails the scenario.

| Expectation | Required fields | Passes when the bot's snapshot at the tick… |
| --- | --- | --- |
| `sees` | `target`, `tick` or `by_tick` | contains the target; with `by_tick`, at any tick in `from_tick..=by_tick` |
| `not_sees` | `target`, `tick` | does not contain the target |
| `position` | `position`, `tick`, optional `target` | shows the target (default: itself) at exactly `[x, y, z]` |
| `acknowledged` | `sequence`, `tick` | acknowledges that command sequence |
| `identity` | `tick` | shows the bot under the player ID from its first join |
| `visible_count` | `count`, `tick` | contains exactly `count` players, including itself |
| `area` | `area`, `tick`, optional `target` | shows the target (default: itself) inside the named core area (`greyhaven_vale::areas()`, the areas of the hosted vale content) |
| `health` | `health`, `tick` | shows the bot's own exact health |
| `target` | `entity`, `tick` | shows the bot's own target as `entity` (`none` for no selection) |
| `event` | `event`, `tick` or `by_tick`, optional `entity` | carries a feedback event of that kind (`damage_dealt`, `damage_taken`, `miss`, `died`, `evade`, `error:<code>`) about `entity`: whom the bot hit, who hit it, who died, who evaded, or the target an error concerned |
| `unit` | `entity` (not `none`), `state`, `tick` or `by_tick` | shows the unit `alive`, `dead` (a corpse or a dead player), `absent`, `in_combat`, `out_of_combat` (alive and not in combat), `evading`, `targets_viewer` or `tapped_by_other` |

Error codes are `no_target`, `out_of_range`, `target_dead`, `not_attackable`, `you_are_dead`, `not_dead`, `invalid_target`, `too_many_intents`, `invalid_inventory_move`, `inventory_full`, `invalid_loot`, `not_loot_owner`, `empty_loot`, `money_overflow`, `no_class`, `not_learned`, `not_ready`, `not_enough_resource`, `stunned`, `already_casting`, `invalid_class`, `not_equippable`, `invalid_vendor`, `not_enough_money`, `chat_throttled`, `invalid_quest`, `quest_log_full` and `quest_incomplete`. Units are named `bot:<name>`, `creature:<id>` (the spawn ID of the vale content) or `npc:<id>`.

A `jump` or `release_spirit` step submits that bare command; `select_target` submits `SelectTarget` for its `entity`; `swing` submits `Swing` with its `facing`, or the facing toward its `entity` in the bot's latest view, and with `until` and `every` it unrolls into one step every `every` ticks below `until`, as a player keeps pressing attack. A swing aimed at an `entity` that stands beyond the bot's standing strike reach (`FamilyMelee::step_in_units`: its weapon's shortest chain reach, less 10 units) steps in instead, a held `Move` marked `stepping_in` (#1249). Before each tick's steps the runner follows that step as `step_in` lines: it re-aims it when the aim drifts by more than about 3°, turns the last step aside so it ends within reach rather than inside the unit (`approach::step_in_facing`), and stops the bot there (`stopped`, #1391); a scripted `move` replaces it. Like `move`, every command takes optional `seq` and `connection_epoch` overrides. A well-formed command the zone refuses, such as a swing while dead, is still `applied`: the refusal arrives as an `error:<code>` event in the next snapshot. `select_target` of a bot that has not joined yet is `rejected:unknown_entity` and sends nothing.

A disconnected bot receives no snapshot, so any expectation on it fails. Other bots keep seeing it until reconnect grace expires.

Digest lines have the form `t=<tick> <bot> p<player> e<connection epoch> ack<sequence> (<x>,<y>,<z>) sees[<bots>] | …`. A bot's own combat state follows while it is not unhurt and idle: `hp<health>/<max>`, `dead`, `target=<unit>` and `in_combat`, then `events[…]` with the tick's feedback (`attack:<source>><target>`, `whiff:<source>` for a swing that hit nothing, `dealt:<unit>:<amount>`, `taken:<unit>:<amount>`, a trailing `!` for critical hits, `miss:<source>><target>`, `died:<unit>`, `evade:<unit>`, `error:<code>`). Ticks where any bot's combat state changes or events arrive are always printed. JSON tick lines carry the same state in `health`, `max_health`, `dead`, `in_combat`, `target` and `events`.

## Control-plane scenarios

```toml
name = "lease-lifecycle"
lease_ttl_ticks = 100
heartbeat_ttl_ticks = 50

[[steps]]
at = 0                      # control-plane time; must not go backwards
op = "assign"
zone = 10
host = "host-a"
expect = "ok"               # optional; or rejected:<kind>
```

| `op` | Fields | Model call |
| --- | --- | --- |
| `register`, `heartbeat` | `host` | `HostRegistry::register` / `heartbeat` |
| `expire_hosts`, `expire_leases` | none | `HostRegistry::expire` / `ZoneDirectory::expire` |
| `assign` | `zone`, `host` | `ZoneDirectory::assign` |
| `reassign` | `zone`, `expected_epoch`, `host` | `ZoneDirectory::reassign` |
| `renew`, `release` | `zone`, `host`, `epoch` | `ZoneDirectory::renew` / `release` |
| `write` | `zone`, `host`, `epoch` | one `advance_tick` through that grant's `FencedZoneRuntime` |
| `prepare` | `transfer`, `entity`, `source`, `destination` | `HandoffRegistry::prepare` |
| `accept` | `transfer`, destination `zone`/`host`/`epoch` | `HandoffRegistry::accept` |
| `commit` | `transfer`, source `zone`/`host`/`epoch` | `HandoffRegistry::commit` |

Leases are named by identity `(zone, host, epoch)`. `source` and `destination` are inline tables: `{ zone = 10, host = "host-a", epoch = 1 }`. Each grant gets its own fenced runtime, so a host can keep trying to write after losing its lease. Rejection kinds are the `ControlPlaneError` variants in snake case, such as `stale_lease`, `lease_expired`, `zone_already_assigned`, `lease_owner_mismatch`, `transfer_id_collision`, `entity_transfer_in_progress` and `transfer_not_accepted`.

After every step the runner reads the directory, epoch floor and handoff records, then checks:

- `single_writer`: at most one granted lease per zone is currently valid, no zone epoch was granted twice, and every directory owner came from a grant;
- `epoch_fenced`: a successful fenced operation presented the current, unexpired epoch; epoch floors never regress; a rejected operation changed no state;
- `handoff_idempotent`: a transfer keeps its ticket and never regresses, repeating a reached phase changes nothing, and each entity has at most one unfinished transfer;
- `retire_after_accept`: a transfer is committed, which retires the source, only after acceptance was observed.

Step lines show owners as `zone<id>=<host>@<epoch><<deadline>`. Violations print `INVARIANT FAIL <name>: <detail>` and fail the scenario. Unit tests in `src/control_plane.rs` feed each check a violating state.

## Load against real hosts (#1359)

`mmorpg-scenario load` is the opt-in, wall-clock counterpart: one real WebTransport session per bot to running zone hosts, each claiming a durable character over the character control and sending the native client's command frames (movement, target selection, swings, spirit release), while a loopback relay counts UDP bytes and can add a fixed one-way delay and seeded loss that QUIC itself sees. Mixes are `crowd` (everyone walks the `vale-wolf-hunt` route from the Greyhaven hub and fights the creatures along it and at the Wolfrun den), `dispersed` (roaming between random creature sites) and `seam` (walking back and forth through the Seam Test seam, following each redirect notice to the other host). It reports join time and claim retries, command→acknowledgement latency, projection cadence and the served tick rate, UDP bandwidth, reconnect churn (`--churn-per-minute`, resumed with the reconnect token), cross-zone handoffs, errors, and each character's progression as last shown before it logged out (`mmorpg.load-run/v2`). `--sites N` sets how many creature sites crowd bots share (local density; 1 puts everyone at one site), and the report's `generator` section times the generator's own timers, so a saturated load generator is not mistaken for a slow host. Bots log out at the join rate rather than all at once, and a bot whose host goes silent keeps resuming its session until the host is back (crash and recovery).

`scripts/load-capacity.py` runs it against release hosts on the deployment's storage (`deploy/greyhaven/compose.yaml`: PostgreSQL primary, streaming standby, RustFS), samples the hosts' operator status and `/proc`, compares every committed profile with what its bot was last shown, and can crash and recover a host under load. It refuses to start without a memory cap (`--memory-max 8G` runs it in its own `systemd-run` scope) or a `--max-players` bound: a Greyhaven host takes about a gigabyte at 64 players. `--host-env KEY=VALUE` passes extra environment to the zone hosts only, such as a heap profiler's `LD_PRELOAD` and `MALLOC_CONF` (#1476). For discovery it sweeps one dimension at a time from a base run (`--base crowd:64 --sweep players=64,128,256,512 --refine 2`: population, `sites` density, `hosts` zones sharing the replicated database, `join` login bursts, `churn` reconnects, `dbdelay` database latency, `loss` network loss), stops a sweep at the first run that misses service quality and bisects towards the cliff, stops a run whose zone stalls or whose memory scope fills, and records versioned parameters, a reproduction command, hardware/build/content fingerprints, the load average, the generator's saturation and, with `--diagnostics`, the window's #1496 work counters and timings with every run (`mmorpg.capacity-run/v2`; `--summarize` prints capacity curves). Its results and the method are in [docs/reviews/capacity/README.md](reviews/capacity/README.md). Timings there are evidence, never gates; no CI job runs either tool.

## Party PvE coordination experiment (#1512)

`mmorpg-scenario party-pve` compares the zone's own simulation of an ordinary party fight with a
client-coordinated candidate. It runs in-process over the same hosted composition as `bots`. A
party of 1, 2 or 5 Wardens fights the Eastwater Fen pack, replaying one recorded script under
simulated round trips. In the candidate, the leader's client runs the fight locally while the
zone batches the party's inputs, confirms the party once per window and stays the one writer.
`--faults` adds tampered, missing, reordered and duplicate batches, colluding clients, a third
party, coordinator loss and host recovery. Each run reports deterministic work counters, bytes,
latencies and corrections, with wall clock as evidence, and ends with `game-server`'s replay
verification (`mmorpg.party-pve/v1`). The candidate exists only in this tool. The result,
which keeps the baseline, is in [docs/reviews/party-pve/README.md](reviews/party-pve/README.md).

## Fight lab (#1906)

`mmorpg-scenario fight-lab` lets bots fight by the fresh fighting rules in the combat sandbox's
zone (Atlas 5.2.i1906). Its fighters are armed with catalog items alone, as every fighter is
(#1908): the sandbox's ten kits, every fight weapon as its plainest item and the sword with a
shield and without (`sword+shield`, `bow`, `staff`, `wand`, `daggers`, `greatsword`, `axes`,
`sword`, `dagger`, `mace`). Every kit meets every kit as two players hostile to each other, and
every kit meets the sandbox's enemy groups (three wolves, two bandits, a brute, two bandits and a
brute). The bots are `mmorpg-fight-bot`'s one brain: each reads only
what the zone shows its player and sends only a player's commands, with a skill (`--skill
novice|average|expert`: reaction time, aim wander, dodge share, thinking time, wits) and seeded
dice. The tool owns no host, rules or numbers. It reports the win share of each pairing, the mean
length of a fight, the winner's health, and where each weapon's damage came from (chain,
finisher, running, backing, airborne, charged, each ability), as Markdown and JSON (`--out DIR`,
`mmorpg-fight-lab`); the same `--seed` gives the same table on any `--threads`. `--mirror` fights
the mirror matches again with the player numbers swapped, and `--trace sword+shield bow` follows
one fight. `--record sword+shield camp fight.json` writes one fight as a headless fight
(`mmorpg-headless-fight`: the sandbox fight it is, the zone's start and both bots' commands,
#1785); the combat sandbox's playback bar opens it with *Load*, plays it again through the page's
own recorder, and its inspector, summary and comparison work on it as on a fight fought in the
page. The table and what it says are in
[docs/reviews/fight-lab/README.md](reviews/fight-lab/README.md).

## Expected outputs

Every `scenarios/<tool>/<name>.toml` has a `<name>.expected` text output. `cargo test --workspace --all-features --locked` requires each checked-in scenario to pass and reproduce its expected output byte for byte. After an intentional change, regenerate the files and review the diff:

```sh
MMORPG_SCENARIOS_UPDATE=1 cargo test -p mmorpg-scenarios --locked
```

## Limits

- The bot runner covers one zone per scenario and every command of wire version 4 (`choose_class` with `class` and `sex`, `use_ability` with `ability` and an optional `entity`, `cancel_cast`), plus `resource` expectations on the bot's exact class resource. `class-abilities` walks a Warden, a Ranger and an Arcanist in a column along the `vale-wolf-hunt` route to Timber Wolf 108 and checks class choice and refusal order, rage from swings, focus and mana regeneration with the five-second rule, the global cooldown, the Aimed Shot cooldown, Firebolt's cast, a movement interrupt, a cancelled cast and an overlapping cast. `vale-wolf-hunt` walks a bot from the hub into Wolfrun Woods along trunk-grid lines: it kills Timber Wolf 108 (aggro, out-of-range and refused attacks, damage both ways, death and corpse), then dies to Timber Wolf 106, which evades home, and releases its spirit to the graveyard with half health, where it stands although it sent a walk while dead. Its steps rely on the vale's deterministic creature levels and wander paths; content changes that move creatures need the scenario retuned. `browser-local-session` scripts the browser demo's session (enter, camera-relative run and strafe, jump arc, area, leave, re-enter) through the hosted runtime. `mmorpg-local-host`'s host tests replay the same steps against the WASM local host and `MatchRuntime` and require byte-identical projections every tick while the player is joined (ticks 1–44 and 51–54). Leaving is modelled differently: the local host removes the unit at once, the hosted runtime after reconnect grace, so the away ticks are not compared. The scenario file and that test are separate copies of the steps; changing one needs the same change in the other.
- Scenarios run in process. Transport framing, datagram size limits, TLS and real reconnect timing are not covered. `scripts/smoke-native.py` and `mmorpg-client`'s loopback test still cover those.
- The deterministic runners have no network mode. `load` (above) drives running `mmorpg-zone-host` processes over WebTransport, but it measures wall-clock capacity and checks no scenario expectations. The full client session lives in `mmorpg-client`, which depends on wgpu and winit unconditionally; `load` speaks the same session frames and character control with its own small bot client.
- The control-plane runner checks the in-memory reference model. It does not check a distributed deployment.

### Inventory vocabulary

`move_item` steps require `source_slot`, `destination_slot` (`u8`) and `quantity`
(`u16`), and support the same sequence/connection overrides as other commands.
`inventory` expectations require `inventory_revision` and `sheet` (presence).
For a present sheet, optional `slot`, `item` and `quantity` are supplied together;
empty slots use item/quantity zero. Expectations read decoded self projections.
The `inventory-resume` scenario checks splitting, refused partial swaps, duplicate
sequences, stale connection epochs, resume, merging, periodic sheets and isolation
from another player's bag.

### Corpse loot vocabulary

`loot` steps require `creature` (`u32` spawn ID) and `died_at` (`u64` death tick),
with the usual sequence/connection overrides. `copper` expectations require
`copper` and `tick`. `loot` expectations require `sheet` (presence) and `tick`;
a present sheet also requires `creature` and `died_at`. All read decoded player
projections. No scenario command supplies money or item rewards.

`corpse-loot-resume` kills wolf 108 at tick 912, refuses a wrong death fence,
settles two copper/two Torn Fur once, refuses duplicate and stale claims, resumes
the same player across connection epochs, rejects the old connection, and sees
the periodic complete bag at tick 920. Existing hunt/scenario outputs stay
unchanged; copper/loot expectations add explicit observations to this scenario.

### Vendor vocabulary

`buy_item` steps require `npc` (`u32`), `offer` (`u8` stock index) and
`quantity`; `sell_item` steps require `npc`, `bag_slot` and `quantity`. Both pass
their values through unchanged and support the usual sequence/connection
overrides; the zone refuses unknown vendors, offers, reach, copper and slots
with feedback events. `use_door` steps require `door` (`u8`) and `open`
(boolean); the zone checks reach and blockers. `vendor-resume` is refused out of
reach on the spawn plaza (for the vendor and the inn door), walks to the inn,
opens its door, walks in to Innkeeper Bram Tolliver behind his bar, sells its
Torn Fur, is refused for
lacking copper and at a guard, sells the Worn Dagger and buys it back after a
connection resume, checking copper and the bag sheet at each step.

### Chat vocabulary

`chat` steps require `channel` (`say` or `yell`) and `text`; the runner refuses
text core would refuse. `chat` expectations check the lines a bot heard at a
tick (or within a `by_tick` window): `target` (the speaking bot) with `text`, or
`count` for the number of lines heard. `zone-chat` covers say and yell ranges
with a bot about 32 m away, the speaker hearing itself, the once-per-second
rate limit and its `chat_throttled` error.

`emote` steps require `emote` (`wave`, `bow`, `cheer`, `laugh` or `point`) and
send it as a zone-local emote. In a `chat` expectation, `target` with `emote`
instead of `text` checks that the bot heard that emote from that speaker; `count`
includes emotes. `zone-emote` covers the 20 m emote range, the speaker seeing its
own emote and the rate limit an emote shares with chat, across a reconnect.

### Quest vocabulary

`accept_quest` steps require `npc` (the giver) and `quest`; `complete_quest`
steps require `npc` (the ender), `quest` and `choice` (the reward index);
`abandon_quest` steps require `quest`. All pass their values through unchanged.
Bots acknowledge their sheets like real clients (#544), so a quest sheet arrives
only on change and quest expectations read the latest sheet the bot received: `quest` with `quest` and `quest_state`
(`active`, `completed` or `absent`) and, for an active quest, optional
`progress` (three objective slots); `marker` with `npc` and `marker`
(`available`, `in_progress`, `complete` or `none`). The `quest_progress` and
`quest_completed` events carry no unit; digests show them as
`quest:<id>:<slot>=<count>` and `quest_done:<id>`. `quest-resume` is refused
out of reach of Marshal Elden Greywatch, walks to him, is refused the locked
second quest, accepts *The Wolfrun Cart*, cannot turn it in at the Marshal (the Tanner takes it),
abandons and re-accepts it, and keeps it across a connection resume while the
Marshal's marker follows the log. The full chain is covered by
`crates/mmorpg-core/tests/content/quest_chain.rs`.

The `strike_swept` event (a directed Heroic Strike, #154) concerns the struck
creature, or the striker for a whiff; digests show it as
`swept:<striker>:<ability>:<side><height>><struck or ->`. Bot steps do not send
directed strikes yet; `crates/mmorpg-core/tests/combat/directed_strike.rs` covers the
coverage rules.

The `blocked` and `guard_broken` events (the Warden's shield guard, #156)
concern the attacker for the defender and digest as
`blocked:<attacker>><defender>:<lane>:<amount>` and
`guard_broken:<attacker>><defender>:<lane>:<ticks>`. Bots do not guard yet;
`crates/mmorpg-core/tests/combat/guard.rs` covers lanes, coverage, breaks, re-guard,
slowed movement and replay.

### Lesson and reset vocabulary

`quest_action` steps require `npc` and send `QuestAction` to it, the way a lesson's steward
starts its exercise (Sergeant Ada Greywatch's courtyard partner, #1019). `sheathe` sends
`SetWeaponDrawn(false)`: quest givers, vendors and doors refuse a drawn weapon
(`error:weapon_drawn`). `reset_character` sends Reset Character (#1525): the zone refuses it in
combat (`error:in_combat`), within two minutes of the last reset (`error:reset_not_ready`,
#1588), releases a dead player and otherwise respawns the player where a released spirit
stands, at no more than half health.

## Gameplay regression journeys (#1524)

Owner decision (Atlas 7.1.i1524): automated journeys protect ordinary play, instrumented manual
playtesting finds what they miss, and a reproducible incident becomes a focused regression
before private alpha. Manual owner testing is never a merge gate. The journeys reuse the
runners above and the hosted tests; there is no separate simulator.

| Journey | Runs | Command |
| --- | --- | --- |
| Solo starter, `scenarios/bots/starter-journey.toml` | every `cargo test -p mmorpg-scenarios` (about 5 s) | `cargo run -p mmorpg-scenarios --locked -- bots crates/mmorpg-scenarios/scenarios/bots/starter-journey.toml` |
| Hosted party and crash recovery, `mmorpg-game-server/tests/party_journey.rs` | opt-in: needs PostgreSQL (about 30 s) | `MMORPG_CHARACTERS_POSTGRES_URL=postgres://… cargo test -p mmorpg-game-server --features postgres --locked --test party_journey` |

**Solo starter.** One new Warden on the hosted Greyhaven composition, 1400 ticks, 33 semantic
expectations against what the zone decided: entry and class; a standing jump that rises 1.2 m
and lands where it left; *A Soldier's Discipline* refused out of reach and *Silence the Horn*
refused while locked; the run into the inn, where Innkeeper Bram Tolliver buys three Torn Fur
(1 copper each) and the Worn Dagger (1), refuses a 4-copper purchase from 3 copper and sells the
dagger back (#1558's per-vendor prices); Reset Character out of combat from inside the inn to
the graveyard at half health, a repeat changing nothing, purse and experience untouched; the
lesson started at the Sergeant, the sparring partner targeted, Heroic Strike refused before
the lesson (`not_learned`) and credited once 15 rage allows; Reset Character refused in
combat; the turn-in at the Marshal paying 15 experience and 1 copper once, and a duplicate
turn-in refused (`invalid_quest`) without a second grant. Death and release stay with
`vale-wolf-hunt`.

**Hosted party and recovery.** Two level 5 Wardens on one real `mmorpg-zone-host` (the
trusted-LAN durable host on PostgreSQL, playtest diagnostics with replay slices on) claim their
characters over WebTransport, form a party through party control (an invite to an unknown name
is refused `NotFound`), and fight one Grain Rat: *Rats in the Granary* credits both from the one
kill, which only the party share can do. The test then marks the moment through the operator
control, waits for the bundle and the zone's replay slice, checks the bundle names neither
character nor player, and runs `--replay` and `--replay-export` on the slice. It waits until
both committed records carry the kill, `SIGKILL`s the host, restarts it, and both players claim
again: the kill and its experience are there once, the party stands, and the next rat is
credited to both. Both log out with the second kill committed. It asserts nothing about the
window after the last snapshot, so it holds under every ADR 0023 crash-loss policy.

**Injected failure.** Removing Reset Character's in-combat refusal (`if false &&` before
`self.player_in_combat` in `crates/mmorpg-core/src/reset.rs`) fails `starter-journey` at its
first affected expectation, `t=1314 expect recruit event error:in_combat FAIL got events[]`, and
then at the turn-in, because the reset teleported the recruit out of the Marshal's reach. Core's
`resets_are_refused_in_combat_released_when_dead_and_bounded_when_repeated` catches it too.

### Coverage

What the automated checks cover, as of #1524. *Core* names `mmorpg-core`'s themed test
binaries, *bots* the scenarios here, *hosted* `mmorpg-game-server`'s process-level tests.

| Capability | Covered | Uncovered or unsupported |
| --- | --- | --- |
| Character entry, class, claim | bots `starter-journey`, `class-abilities`, `session-resume`; hosted `party_journey`, `persistence_host` | — |
| Walking, jumping, landing | bots `starter-journey`, `browser-local-session`; core `world/movement.rs`, `combat/action_traversal.rs` | climbing, swimming and falls in a hosted journey (core `world/climbing.rs`, `world/water.rs` only) |
| Soft-lock recovery | core `world/soft_locks.rs` (crease slide, cradle), `world/reset_character.rs`; opt-in `world/stuck_sweep.rs` (`--ignored`, about two minutes in release); Reset Character through sessions in `starter-journey` | a wedged body reset in a hosted journey (core only) |
| Catalogue-wide seeded quest transitions (#1845) | core unit tests `quest_transition_tests::` enumerate authored quests, prerequisites, missing objectives/loans, item use and each turn-in choice | Does not establish traversal or encounter liveness; use the gameplay journeys for that. |
| Quest accept, objective, turn-in | bots `starter-journey`, `quest-resume`; core `zone/quests.rs`, `content/quest_chain.rs`, `content/apprenticeship.rs` | — |
| Duplicate and refused grants | bots `starter-journey` (turn-in), `corpse-loot-resume` (loot), `stale-and-duplicate-commands`; core `content/incident_receipts.rs`; hosted `party_journey` (kill paid once across a crash) | — |
| Reachability and prerequisites | core `content/region_quests.rs`: every quest's chain ends at a first quest, its giver, ender and hunted creatures are placed (`every_quest_is_reachable_with_its_people_and_creatures_placed`) | quests needing a story decision or a timed incident are reachable only through their own module tests |
| Rewards and inventory capacity | core `content/reward_capacity.rs`, `zone/inventory*.rs`, `zone/loot_settlement.rs`; quest copper and experience in `starter-journey` | a full bag at a quest's item choice through sessions |
| Vendors and prices | bots `vendor-resume`, `starter-journey`; core `zone/vendor.rs` | — |
| Combat, targeting, training targets | bots `vale-wolf-hunt`, `class-abilities`, `warden-guard`, `starter-journey`; core `combat/*`; Action Lab (manual) | directed strikes and timed swings from bots (core only) |
| Death and release | bots `vale-wolf-hunt`; core `world/reset_character.rs` | — |
| Party shared objective | hosted `party_journey`; core `zone/parties.rs`; in-process `party_encounter_tests.rs` | bots have no party actions; party objectives across a zone seam |
| Durable reconnect and crash recovery | hosted `party_journey`, `persistence_host`, `handoff_hosts` (crash points); in-process `persistence/recovery_tests.rs` (crash-loss policies) | — |
| Incident capture and replay | hosted `party_journey` (mark, bundle, `--replay` to the same canonical state, `--replay-export` with the fight's commands); recorder in `diagnostics::replay` unit tests | incidents older than the record's bound ([diagnostics](DIAGNOSTICS.md#replay-slices)) |
| Client presentation, input, timing | native and browser smokes, `profile-browser.py`, review shots (GPU, opt-in) | not reproducible from a server slice |

### From a playtest incident to a regression

1. Play on a durable host with `MMORPG_OPERATOR_DIR`, `MMORPG_DIAGNOSTICS_DIR` and
   `MMORPG_DIAGNOSTICS_REPLAY=1` ([diagnostics](DIAGNOSTICS.md)); when something goes wrong,
   `mmorpg-zone-host --operator DIR mark <label>` with a label naming the symptom
   (`quest-credit-missing`, `stuck-at-mill`).
2. The bundle's `summary.json` holds the build (commit, protocol ID, content revision), the
   configuration, each zone's epoch and committed tick at the trigger, and the slice's file,
   ticks and SHA-256. Write the gameplay symptom beside it; the bundle holds no names or chat.
3. `mmorpg-zone-host --replay SLICE` replays the zone's work; `--replay-export SLICE OUT` moves a
   copy off the host. A server-side symptom that replays is deterministic: reduce it to the
   commands and state that matter and add a bots scenario (when the runner's actions express
   it) or a test in the owning crate's themed binary, with the symptom as its assertion.
4. A symptom that does not replay (a client's picture, input or timing) goes to the native or
   browser evidence instead; contention goes to the recorded scenario's injected conditions.
5. A slice reaches back only as far as the host's bounded replay record (about 8 MiB of
   journal at least): mark promptly. Without `MMORPG_DIAGNOSTICS_REPLAY=1` the summary says
   the capture carries no replayable inputs; reproduce from its committed tick and the symptom.

### Findings (2026-12-05)

1. **Bug, open: the courtyard sparring partner never lets the recruit out of combat.** After
   *A Soldier's Discipline*'s drills, Sergeant Ada Greywatch's partner (creature 3400, 1 damage
   every 5 s) follows the recruit anywhere within its 40 m leash: to the Marshal, across the
   plaza and into the inn. The recruit stays in combat until it kills the 150-health partner or
   leaves the leash, so Reset Character is refused all that time. `starter-journey.expected`
   shows it (`in_combat` from tick 992 to the end). Not fixed here: whether the partner should
   stand down, calm or leash shorter after the lesson is a design choice, and a stand-down from
   the drill's credit would run inside the damage path.
2. **Regression, fixed in #1583: replay slices lost their journal.** Since ADR 0023 (#1548
   step 2) a durable host appends no rows to `mmorpg_persistence.journal`, so #1496's slice was
   the last checkpoint alone (`records: 1`, `sameCanonicalState: false`). The storage worker
   now records the accepted inputs in memory under `MMORPG_DIAGNOSTICS_REPLAY=1`, whatever the
   crash-loss policy, and `party_journey` requires the slice to replay to the same state.
3. **Unverified: an admitted record below the ground stays there.** A test seed placed two
   characters 10 m under Millbrook's terrace; the host admitted them and they stayed under the
   terrain. No real path is known to write such a record; Reset Character frees one.
4. **Intentional restriction:** *Silence the Horn* stays closed after the first lesson. It
   teaches Shield Bash, a level 2 technique, and lessons open only to a class that can learn
   theirs at its level; the first lesson's 15 experience does not reach level 2.
5. **Harness defects found while writing the journeys and fixed in them:** a seeded quest log
   needs its prerequisite chain turned in, a fresh claim is bound to the party service about
   100 ms later, a seed must stand on the terrain, and a Warden needs to hold a small creature
   between about 0.7 and 1.4 m to hit it.
