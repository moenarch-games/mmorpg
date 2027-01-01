# One fight core: the rules of a fighter live in `sim-fight`, and one adapter plugs them into the zone

Status: accepted (owner direction 2026-12-12, #1904, part of #1896). Greyhaven, the Redbrand Depths and training use this core for all seven classes. Atlas 5.2.i1904 to 5.2.i1904-7 and 5.2.i1916 record the decisions; amended 2026-12-14 by 5.2.i1914 (the picture follows the skeleton).

## Context

The fighting system is being built fresh (#1896, Atlas 5.2.i1896). Step 1 (#1897) put the new input rules on top of the existing strike code. In the owner's playtest the sword floated off the hand and the animation disagreed with the move: a fighter was assembled from three separately timed sources, the hurt volumes measured off the art clips, the blade path measured off the clips separately, and the art model's own clip in the browser.

Owner, 2026-12-12: "This is exactly what I wanted to avoid. It seems like the versions you built are polluted with old state, and we again have an incompatibility between the animations and moves." Then: one skeleton leads, "fresh and with capsules", and the feel is worked out in a standalone demo first ("this didn't get you confused"). After approving the demo with seven weapons and a bot arena: "I think we can use this basic combat system as the basis for mmorpg. You tried to integrate it before and we had multiple systems clashing together and competing and having duplication, so make sure this doesn't happen again."

A promise not to mix the systems again is not enough; the first attempt also meant not to. The boundary has to be one the compiler and the tests hold.

## Decision

### The rules of one fighter are a crate that cannot reach the old combat code

`sim-fight` depends on `libm` and `serde` only. It holds everything a fighter's body does:

- the data of `content/fight/` compiled into rules (motions, stances, weapons, class slots, feel);
- one skeleton of joint-to-joint capsules, solved from a 25-channel pose, with the weapon fixed in its hand;
- the fight driver of one fighter: which move a press begins, chain, charge, commitment, the queue of one press, the opening;
- the geometry of a blow: the line the weapon really sweeps between ticks, against plain capsules.

It is host-agnostic: the host tells it facts (grounded, stunned, bar, cooldowns) and presses, and receives decisions (a move began, a cut is under way, a shot leaves, a roll is granted, how fast the body may turn and move). It owns no world, no damage and no movement, so it duplicates none of the zone's.

It was ported from the approved demo's rule core and compared against it: poses to 0.002 mm over every tick of every move, and move timelines tick for tick.

### One adapter, one owner per capability

`mmorpg-core/src/fight.rs` is the only code that connects `sim-fight` to the zone. In a zone that plays by the fresh rules, each capability of a player fighter has exactly one owner:

| Capability | Owner | Not used for a fresh fighter |
| --- | --- | --- |
| Which move begins, its timing, chain, charge, commitment | `sim_fight::Fighter` | swing timer and queue, action graph, combo, stance, guard, directed strikes, cast times, global cooldown |
| Body pose and hurt volumes | the fighter's skeleton | hurt tracks measured off clips |
| Where and when a melee blow lands | the weapon line the skeleton sweeps | strike tables, blade traces, `melee.rs` strike resolution, cleave and flank rules |
| Which blows of a tick land (#1912) | the adapter's exchange (`mmorpg-core/src/fight/exchange.rs`): accepted where found, landed together | landing in player order |
| Where a shot leaves | the skeleton's weapon | launch points by projectile kind |
| What is drawn | the dressed figure following the simulation joints and weapon line, with capsules for inspection or while loading (Atlas 5.2.i1692-2) | independently timed attack clips, duplicate held items, clip-driven trails |
| Damage, death, threat, reward credit, combat log | the zone's damage functions, without dice | shared, one implementation |
| Statuses and their payoffs | the zone's auras | shared |
| Class bar and cooldowns | the player's resource clock and cooldown list | shared |
| Knockback, leap, blink, stagger | the zone's forced movement and reactions | shared |
| Dodge roll | `sim-movement`'s roll, started when the fighter grants it | shared |
| Where the body is | the zone's movement and physics, scaled by the fighter's steer | shared |
| What an ability does | the ability catalogue and its executors | shared |
| Which weapon and shield a fighter holds (#1908) | the equipped items: the main-hand item's fight weapon and a shield item in the off hand, named in the item data | a weapon picked directly, the main hand's family, the class |

"Shared" means the zone has one implementation and both rule sets call it; nothing is copied.

Since #1908 (Atlas 5.2.i1908) the last row has one owner too. Before it a fighter's weapon was either picked directly (a canonical field, a fight input and the sandbox's weapon name) or guessed from the main hand's family with a class default behind it. Now an item names its fight weapon, the adapter reads the two hands, and hands that name none have a body and no move.

### The picture follows the skeleton (#1914)

Owner, 2026-12-14 (Atlas 5.2.i1914): combat and visuals go together, so they meet at the skeleton. `sim-fight` owns a fighter's skeleton and every combat motion. The presentation takes both as given:

- a character model is skinned to that skeleton and follows its pose;
- a held item follows the skeleton's weapon line (#1910);
- the presentation adds the look (meshes, materials, effects, trails, secondary motion) and nothing else. It never picks, times or reshapes a combat pose, and nothing it draws changes reach, hurt volumes or timing.

For a fresh fighter this replaces the presentation's own pose and clip choice. Whether non-combat motion (locomotion, idle, traversal, emotes) also comes from `sim-fight` or stays presentation clips retargeted onto the same skeleton is open (Atlas 5.2.i1914-2).
### Foes: creatures on the skeleton (#1916)

The demo's enemies fight by the same core (Atlas 5.2.i1916). A creature template names the foe it is (`fight` in its creature file), and a zone that binds the fresh rules gives it that body; every other creature, and every creature of a zone that does not, keeps its own. For such a creature each capability has one owner too:

| Capability | Owner | Not used for a foe |
| --- | --- | --- |
| Its body: a humanoid on the fighter's skeleton with its club, a wolf's eight capsules | `sim_fight::Foe` and `content/fight/foes.json` | the family's measured body plan and its hurt tracks |
| Its attack once begun: the motion or lunge, its turning and carry, a heavy blow's ring | `sim_fight::Foe` | the wind-up and contact ticks of `creature_attack.rs`, set-piece lunges, creature abilities |
| Where and when a blow lands | the club's swept line, the wolf's head and the ring against the units it fights | the creature hit table, `blow_lands`, the bite's reach check |
| When it attacks: target, approach, cooldown, the heavy choice | the zone's creature AI (`ai.rs`, the creature swing step), reading the foe's reach, speed, turn, cooldown and heavy share from the data | a second AI: none exists |
| Where the body is, and that a carry ends at the body it meets | the zone's movement and physics | |
| What a hit costs, threat, death, rewards, the throw | the zone's damage functions without a miss or a critical, its forced movement | shared |
| What is drawn | the same joint mapping for bandits and brutes, the wolf's capsules, the zone's club and ring | independent creature attack clips and duplicate stick figures |

The adapter ticks a foe's attack in the creature swing step, after the bodies moved, and accepts what it touches. Its blows land with the fighters' at the end of that step (Atlas 5.2.i1912). The decision when to begin stays in `combat.rs` beside every other creature's. A foe's state mid-attack is canonical (`FoeState`).

### Guards

- `sim-fight`'s dependencies are asserted by the crate-boundary test (`mmorpg-game-server/tests/dependency_boundary.rs`).
- A test reads the adapter's source and fails when it names the old strike machinery.
- A fresh fight emits none of the old strike events and leaves the old per-player combat fields at rest; the canonical validity check enforces that state.
- The old combat commands are refused in a fresh zone.
- A foe raises none of the earlier creature attack's events and never holds its pending attack, and a canonical snapshot with both is invalid (`tests/combat/fresh_fight.rs`).

### The parity gate carried over from the geometry campaign

The geometry-harmony campaign (#1692) ended in this fight core, but its completion gate (2026-12-11, "owner playtest (approved)") still has to be shown, here for the fresh fighters under #1896:

- For a real equipped humanoid in normal play and in the sandbox, the same canonical simulation sample, presentation sample and actual geometry are traceable.
- An intentional detached grip, shifted joint or wrong tick fails the parity check.
- It uses actual assets and ordinary commands, compares live and replay, and covers draw/sheathe, weapon swap, locomotion, attack, jump/landing and interruption.
- A moving-sequence capture with independent layer toggles shows it, not just a still of each component.
- Simulation authority, replay and unrelated balance do not change unless explicitly approved.
- Any unavailable verification is recorded as such, and incomplete backends stay visible.

Same-tick strike samples and hurt volumes over live and replayed models are drawn since #1929. A review on 2026-12-26 (agent finding) found no numeric parity report, no two-handed case, and no run on both native and WebGPU.

### World integration

Deleted now: step 1's hybrid, the path from a fresh press into the old strike code and the hooks it needed.

Greyhaven and the Depths bind the authored roster during content construction. Thorn inherits Garrick’s motions while the instance owns encounter phases. The zone refuses earlier combat inputs and enemy selection. Historical scenarios and tests still use the earlier implementations in the right-hand column.

### The demo and the lab

The demo's rule core is the specification this port was checked against. Feel and balance are still tried there first (Atlas 5.2.i1904-2, 5.2.i1904-6). Two rule sets must not drift: a change approved in the demo is made in `sim-fight` and the data files, and the parity comparison is rerun. Moving the lab's bots onto `sim-fight` itself, so that only one rule core exists, is the intended end state and not part of this step.

Since #1906 (Atlas 5.2.i1906) the balance lab's bots fight in the zone itself: one brain (`mmorpg-fight-bot`) reads only what the zone shows a player and sends only that player's commands, so the table (`mmorpg-scenario fight-lab`) measures the game's own rules and numbers through the one adapter, and no second host, damage model or ability table exists for it. The demo stays the place where hand feel is tried first; its bot arena is no longer the balance reference.

## Consequences

- A fresh fighter cannot disagree with itself: pose, hurt volumes, blade path and picture are one computation.
- The rule set is fixed by zone content. A player cannot switch rules through an input or a client setting.
- Human melee attacks and the Timber Wolf use foe bodies in zones that bind the new rules. A template can opt into a special wind-up. The zone owns its timing and existing spell, signal or area effect. A special and an ordinary motion cannot overlap. Other animals and monsters, including ogres, retain the attack clocks and contact points measured from their own rigs. Each contact is tested against the fighter with the same capsule test as the wolf. The Greyhaven binding rejects an attacker with neither motion source.
- The projection carries the private viewer bar, visible player and foe poses, and the heavy blow's warning circle. Connected clients trace placement rings against their reconciled movement world. The server repeats the trace for the cast. Moving obstacles can differ between a preview and release. Helped-target markers and swept-line debugging still require the local host.
- Shared services still carry rules written for the earlier combat. Those that would change a number for a fresh fighter were switched off under the fresh rules (movement stance, faith for damage dealt, rage for a hit taken, passive bar regeneration). Companions use the same landed-blow rule as other combatants. A foe with a skeleton no longer inherits the earlier template’s invisible shield against arrows and class strikes.

### Connected fight bars

The zone projects the viewer’s weapon, shield, chain, charge, opening and placement
through `FightBar`. Both clients reconstruct the same slots as the local host with
`ZoneSnapshot::fight_view`, using the existing class, resource and cooldown fields.
The viewer receives neither queued inputs nor another player's private bar. Camera
direction is a request. The zone still resolves assistance, contacts and costs.


### Dressed players in connected worlds

The simulation publishes a sword sample or the final pose channels for each
visible player, with only the IDs of the items in hand. The projection omits
queued presses, sweep history and contact decisions. The client places these
poses relative to its interpolated root. The host resolves collisions using the
original unquantised channels and exact body positions.

The native and WebGPU renderer cache the dressed model’s joint indices and
socket offsets. An active pose moves the joints and their attachments together.
Between attacks the authored walk and idle continue under the arm grips.
Climbs and emotes keep their full clip. To fit a new model, supply the joints
listed by `units::fight_rig::JOINTS` and the two weapon and left shield sockets.
