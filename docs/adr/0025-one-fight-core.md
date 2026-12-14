# One fight core: the rules of a fighter live in `sim-fight`, and one adapter plugs them into the zone

Status: accepted (owner direction 2026-12-12, #1904, part of #1896). Implemented for player fighters in the combat sandbox; creatures, the other four classes and the world follow (#1896 steps 2 and 3). Atlas 5.2.i1904 to 5.2.i1904-7 record the decisions; amended 2026-12-14 by 5.2.i1914 (the picture follows the skeleton).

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
| Where a shot leaves | the skeleton's weapon | launch points by projectile kind |
| What is drawn | the skeleton's capsules and weapon, as the zone has them | art models, clips, item boxes, clip-driven trails |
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

### Guards

- `sim-fight`'s dependencies are asserted by the crate-boundary test (`mmorpg-game-server/tests/dependency_boundary.rs`).
- A test reads the adapter's source and fails when it names the old strike machinery.
- A fresh fight emits none of the old strike events and leaves the old per-player combat fields at rest; the canonical validity check enforces that state.
- The old combat commands are refused in a fresh zone.

### What was deleted, and what the world switch deletes

Deleted now: step 1's hybrid, the path from a fresh press into the old strike code and the hooks it needed.

Deleted at the world switch (#1896 step 3), once creatures and the other classes fight on the skeleton: the right-hand column of the table above, for every zone.

### The demo and the lab

The demo's rule core is the specification this port was checked against. Feel and balance are still tried there first (Atlas 5.2.i1904-2, 5.2.i1904-6). Two rule sets must not drift: a change approved in the demo is made in `sim-fight` and the data files, and the parity comparison is rerun. Moving the lab's bots onto `sim-fight` itself, so that only one rule core exists, is the intended end state and not part of this step.

Since #1906 (Atlas 5.2.i1906) the balance lab's bots fight in the zone itself: one brain (`mmorpg-fight-bot`) reads only what the zone shows a player and sends only that player's commands, so the table (`mmorpg-scenario fight-lab`) measures the game's own rules and numbers through the one adapter, and no second host, damage model or ability table exists for it. The demo stays the place where hand feel is tried first; its bot arena is no longer the balance reference.

## Consequences

- A fresh fighter cannot disagree with itself: pose, hurt volumes, blade path and picture are one computation.
- Until the world switch the repository holds both rule sets, separated per zone. They never meet inside one fighter.
- Creatures in the sandbox still fight by their own bodies and attacks; the meeting points are plain capsules and lines.
- Online play needs the fighter's state in the player projection; until then only the browser's local host shows fresh fights.
- Shared services still carry rules written for the earlier combat. Those that would change a number for a fresh fighter were switched off under the fresh rules (movement stance, faith for damage dealt, rage for a hit taken, passive bar regeneration). Known to remain until creatures are converted: a creature's shield front turns aside a class ability's weapon strike but not a weapon's cut, and a fresh fighter's minion still rolls the hit table.
