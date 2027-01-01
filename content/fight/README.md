# Fresh fighting rules

The tables of the fresh fighting rules (#1896, #1904, #1908, #1916, Atlas `5.2.i1896` to `5.2.i1896-12`,
`5.2.i1908`, `5.2.i1916`, `5.2.i2115`, `5.2.i2145`). Greyhaven, the Redbrand Depths and training bind the authored rules at content construction.
Add each new enemy to the roster or supply measured contact frames for its own rig.

The `sim-fight` crate owns the files' shape and everything a fighter's body does with them
(`crates/sim-fight/src/source.rs` reads them, `rules.rs` compiles them, `figure.rs` is the
skeleton, `fighter.rs` the driver, `foe.rs` a foe's body and attacks). `mmorpg-core` only loads them
(`crates/mmorpg-core/src/content/fight.rs`: every weapon, with a shield where it takes one, with
every class and without a class, and the kit of empty hands, compiled once, with
each move's ability resolved in the catalogue) and plugs the
fighter into a zone through one adapter (`crates/mmorpg-core/src/fight.rs`). The numbers are data;
what an effect `kind` does is code. The files are part of the
[tuning loop](../../docs/TUNING.md): `check-content` runs the loader over them and `bun run dev`
reloads the local zone on an edit. The editor's schemas (`content/schemas/fight-*.schema.json`)
say only that each is a versioned object, since `sim-fight` links no schema generator; the loader
names what is wrong with a file. These first values are untuned.

| File | Holds |
| --- | --- |
| `tuning.json` | The aim help's cones and range, what a hit gives the class bar, how long an opening lasts, the chain's window, and the feel of commitment: the pace of every motion, how fast the body may turn while a move winds up and while it cuts, the share of running speed a strike, the air and backing off leave, and how far a strike follows the look up and down. |
| `motions.json` | The `stances` a fighter rests in, one per weapon, `fists` for empty hands, `unarmed` for unsupported items and `foe` for a humanoid foe, and the `motions`: poses of the capsule skeleton at keyed times, the span in which the limb cuts (`cut`, with which limb) or the time a shot leaves (`release_ms`), and the `step_cm` the motion carries the body ahead. |
| `weapons/<weapon>.json` | A fight weapon: its `gear` on the skeleton (kind: `fists`, `blade`, `axe`, `mace`, `staff`, `wand` or `bow`; length, thickness, two-handed or one in each hand), its `chain` (three moves, the last its finisher), its move while `running` forward, `backing` off and `airborne`, its `charged` tiers (the move a release strikes with once the input was held `hold_ms`), and what it changes in its class's `slots`, in slot order: a substitution applies only to a class slot marked `weapon_override`. A change marked `without_shield` holds only while no shield is on the off arm, so a one-handed weapon keeps the class's Shield Bash with a shield and bashes with its own blow without one; an unmarked change always holds. |
| `classes/<class>.json` | A class's four ability `slots`, in input order: the ability, the `empowered` version an opening turns it into, the motion of each, its `cost_percent` of the class bar, an optional `cooldown_ms` (at most the ability's own cooldown in the catalogue, which a projection measures a cooldown against), its aim help and whether it is `placed` on the ground (an enemy on the aim line takes a placed spell, but not a leap, to the ground under it). Every playable class needs a file named for its stable class name. Only slots marked `weapon_override` take weapon substitutions, so a staff never turns a Druid spell into a Warden bash. |
| `moves.json` | The abilities only these tables use, in the [ability format](../abilities/README.md) without a learn level or cost: weapon moves that loose something, the stronger versions of class abilities, and the bashes of the weapons without a shield. |
| `foes.json` | The creatures that fight on a skeleton (#1916), by the name a creature template gives in its `fight` key: the `body` (a `humanoid` on the fighter's skeleton `height_cm` tall in a stance with its club `gear`, or a `wolf`'s eight capsules), what the zone's creature AI reads (`reach_cm` centre to centre, `speed_cm_per_second`, `turn_degrees_per_second`, `cooldown_ms` least and most from an attack's start, `heavy_percent`, how a humanoid still turns while it winds up), whether it `shrugs_light_hits` ([heavy enemies](#heavy-enemies)), and its `attacks`: a `motion` of `motions.json` whose cut strikes with the club, or a `lunge` (crouch, turn, wind-up, spring, stretch, recovery, settle; real time, not paced), each with its `damage_percent` of the creature's damage and its `reaction`, and a heavy blow's `ring` (radius, how far ahead it lies, until when it follows the foe, its own damage and throw). The zone decides when a foe attacks and what a hit costs; `sim-fight` owns the body, the attack and what it touches. |

A move names its motion and either the weapon's own `strike` or an `ability` by string ID, from
`moves.json` or a class file under `content/abilities/`; every ability a file names must be in the
catalogue, or loading fails. Two moves:

```json
{ "motion": "sword-chop", "strike": { "damage_percent": 160, "cleave": 3, "reaction": "stagger" }, "recovery_ms": 480, "opens": true }
{ "motion": "bow-shot", "ability": "split-shot", "aim": "magnet", "shots": 3, "spread_degrees": 5, "recovery_ms": 500, "opens": true }
```

- `strike`: the weapon's damage by `damage_percent`, on up to `cleave` units the limb's line
  really sweeps through during the motion's cut, with a `reaction` (`stagger`, or `knockback` by
  `throw_cm`). A blow that connects always lands: there is no miss and no critical.
- `ability`: loosed at the motion's release from the hand the skeleton holds out, or, on a
  motion that cuts, landed on the unit the limb sweeps into.
- `aim`: `exact` (default: flies or lands where the reticle points), `magnet` (bends at release
  to the enemy nearest the reticle inside `tuning.json`'s magnet cone and leads its movement) or
  `sticky` (picks within the wider cone; meant for ally spells, not used by a kit yet).
- `shots` and `spread_degrees`: the ability is loosed this many times at once, fanned this far
  apart.
- `recovery_ms`: until the next basic move may begin; for a charged or slot move, until any move
  may.
- `opens`: a hit of it fills the class bar by the opening gain and opens the window in which the
  next class ability is its `empowered` version.

## Heavy enemies

A foe with `"shrugs_light_hits": true` in `foes.json` is heavy (#2115, Atlas `5.2.i2115`); the
Redbrand Brute is. It keeps its attack and its place through light hits: the chain's first two
moves and the `running`, `backing` and `airborne` moves. They cost it the same health and it
flinches, but their stagger, throw or stun does nothing to it. The charged tiers and the class
slots interrupt and throw it like anyone.

The chain's finisher does so once (#2145, Atlas `5.2.i2145`). Whatever staggered, stunned or threw
it, the foe is braced from then on and shrugs off finishers like light hits, until it has carried
an attack through to the end of its cut, hit or miss. An attack that a charged tier or a slot ends
does not count. It is not braced when it spawns, and no longer once it dies or gives up and goes
home.

The rule goes by the move, not by its numbers, so it also covers the moves that loose an `ability`
(the wand's Repelling Bolt while backing off, its finisher's Arc Burst). Such an ability counts as
the heaviest move of any kit that names it: a charged tier or a slot before a finisher, a finisher
before a light move. Give a heavy version its own ability. The key belongs to the foe, so every
creature template that names that foe shares it. Creatures at least 1.4 m across shrug off every
weapon blow without it, as before (Atlas `5.2.77`).

## Which weapon a fighter holds

A character fights with the weapon it has equipped (#1908, Atlas `5.2.i1908`). The equipped items
are the only owner of what a fighter holds; nothing is picked directly and nothing is guessed from
a weapon family or a class:

- A weapon item names its fight weapon in the item data: `fight` in
  [content/greyhaven/items/weapons.json](../greyhaven/items/weapons.json), the name of a file
  under `weapons/` here. `pair` marks one item that is a weapon in each hand (the Worn Daggers,
  the Worn Hand Axes): it takes both hands, as a two-handed weapon does.
- A shield is an off-hand item marked `shield` in
  [armour.json](../greyhaven/items/armour.json). It is carried only beside a striking weapon
  held in one hand (`sword`, `mace`, `dagger`); beside a bow or a wand it is not.
- All current weapons have moves and models. The spears use the pole motions, the maul
  and great hammer share one heavy kit, and the great axe has its own reach and sweep.
  New items can reuse a kit by naming it and supplying their own equipment model.
  For a new kit, add a weapon file, a stance, and entries in `WEAPONS` and `FIGHT_KITS`.
  Unmapped items still fail closed.
- An empty main hand uses [fists](weapons/fists.json), without a shield or class slots.
  Its two zero-length lines track the knuckles. Tune the strike radius with `thickness_cm`,
  and set `with` to `off-weapon` on a motion's cut to strike with the other fist.
  The sandbox accepts 0 to clear either hand. Omitting a hand keeps the entry item.
- Every class starts with a weapon it can fight with: Warden sword and shield, Ranger bow, Rogue
  a pair of daggers, Arcanist and Necromancer a wand, Druid the staff, Cleric the mace.
- A sandbox fight names the items its trainee and partner fight with (`mainHand`, `offHand`
  beside `fresh`); the sandbox's picker and its number keys set them.

The mace, the one-hand dagger and the shieldless bash (Atlas `5.2.i1908-2`) came from the approved
demo. The spear and new great weapons use provisional tuning. The mace's and the dagger's numbers are first tuning from its bot
fights.

### Contact for existing creature clips

For an animal or monster with an authored contact point, keep its movement and
wind-up in the zone. On the announced tick, `fight_creature_contact` places that
part on the creature and tests it against the target's capsules with the same
`sim_fight::sweep::touch` call as the sampled wolf's jaw. This supports a point
(the boar's tusks or the bear's paw) and a segment (the wolf's jaw). It preserves
the creature's existing attack timing, including follow-up blows. A family that
needs continuous contact across frames still needs a sampled motion in `sim-fight`.

### Inspecting the character pose

In the WebGL combat sandbox, use **Stick figures** to compare the dressed humanoid
and its hurt volumes. Both modes use the current simulation sample, including when
stepping a recording. **Combat geometry** on the timeline draws the joints and volumes over the fitted models.

[The rig adapter](../../web/src/world/units/fight-rig.ts) resolves each dressed
model's bind joints once. It reads the endpoints of the ten humanoid segments,
in `sim_fight::figure::BONE_PARTS` order, and offsets each wrist by its grip socket.
Between combat motions, the presentation mixer plays movement and idle clips
on the same joints. The arms keep their grips except during climbing, mantling
and emotes, which use both hands and temporarily hide the gear. Combat poses
restore the simulation joints and use static finger grips. The existing drawer keeps the weapon on
the simulation line. For a different rig, map its joint names and palm sockets
and check both hands with [the rig test](../../web/tests/fight-rig.test.ts).

## Original sword motion in the sandbox

Training uses the original sword and wolf animations by default. The sword clip supplies the grounded basic chain.
The source is Quaternius' [Universal Animation Library 2](https://quaternius.com/packs/universalanimationlibrary2.html)
(Standard GLB, CC0). The game reads the committed `sword-combo.bin`. To regenerate it
after fetching the character bundles, run from the repository root with the asset-tooling checkout alongside it.

```sh
cd web
bun scripts/bake-fight-clip.ts ../../asset-tooling/assets/canonical/quaternius.universal-animation-library-2-standard.ual2-standard-glb/UAL2_Standard.glb
```

The baker checks the source hash and samples the original tracks on the Ranger at 60 Hz.
It writes the forward root offset, joint anchors, blade and shield directions and 18 rotations
as little-endian floats. Hand rotations describe the equipped sockets so each skin can use
its own bind pose. The zone applies movement through its collision step and uses the equipped
item's length. Rendering reads that same pose and never reports hits.

Holding attack plays all of `Sword_Regular_Combo` at source speed. At frames 26 and 58
a released attack exits through `Sword_Regular_A_Rec` or `Sword_Regular_B_Rec`.
For another chain, supply its source tracks and lengths in the baker and map its sections,
recovery exits and active intervals in `crates/sim-fight/src/clip.rs`. Check the weapon
sweep against the projected tip and the socket on both bodies. Movement, charge, aerial
moves and other weapons still use their existing motions.

## Wolf motion and contact

With the same authored option, the Timber Wolf uses the fetched Greyhaven wildlife
model. Run `cd web && bun scripts/bake-wolf.ts` from the repository root after
fetching the bundles. Commit the regenerated `wolf.bin` with its source changes.
The sampler and WebGL loader share the default wolf's coat shaping. All default
WebGL wolves use the fuller ruff, broader paws and coat colours. Only the authored
fight uses sampled combat poses.

The sampler fits the idle bounds to 90 cm and writes 20 anchors per frame as signed
little-endian millimetres. The five 24 fps clips include both endpoints. The zone
interpolates adjacent samples and projects the clip, time, facing and feet to the
renderer. The 13 hurt capsules cover torso, neck and skull plus two segments per leg
and two for the tail. Each pair shares a sampled joint (the lower leg or Tail5).
The eight-capsule demo wolf keeps its original geometry.
A separate short capsule follows the front of the skinned muzzle during bite checks.
The asset has no jaw bone. The jaw radius is 6.5 cm, and attack travel leaves 104 cm
between body centres for the muzzle and target. This clearance applies to attack
steps, not voluntary movement. A hit after the bite interrupts the remaining recovery.

## Migrating a move or creature

The reference fight runs in the WebGL combat sandbox with the authored option
enabled. It covers the grounded sword chain and the Timber Wolf. Other player
moves, including unarmed attacks, and the bandit and brute still use the sandbox
motions. The world uses the same motions on WebGL, WebGPU and native clients.

1. Pick one encounter and one complete action. Record the current behaviour and
   identify the equipped item or creature attack that selects it. For example,
   a bandit club swing can reuse the humanoid rig and exercise an AI attacker.
   Keep the existing fallback for other loadouts.
2. Start from a licensed clip on the intended rig. Record its origin, scale,
   facing, frame rate and duration. Use [sampleClip](../../web/scripts/motion-samples.ts)
   for both endpoints and frame validation. The baker selects tracks and writes
   the values the simulation needs. Commit the regenerated data with its reader.
3. In sim-fight, match clip order, anchor order and units to the baker. Preserve
   the original swing through follow-through. Place transitions at exits and
   recoveries. Keep the weapon socket or biting point separate from hurt volumes.
   Split a limb where a straight line misses a visible bend. Check the entire
   body fits the zone’s hurt volume capacity.
4. Let the zone apply travel against collision and resolve contact and damage.
   Project the same pose and clock to the client. Fit skin to joint lines and
   equipment to sockets. Changing a hurt radius must leave the mesh unchanged.
5. Record a fresh duel after changing baked content. Keep the matching build for
   older recordings. Toggle **Combat geometry** on the same paused frames during
   approach, impact, recovery, hit reaction and death. Check both hits and misses.
   Compare the zone’s live hurt volumes with the projected lines as in
   [fresh-fight.test.ts](../../web/tests/fresh-fight.test.ts). Between samples,
   linear interpolation can differ slightly from the skinned mesh.
6. Once the motion reads clearly, tune timing or angles in the shared rules.
   Check the affected matchups in the fight lab before widening the rollout.

### Creature specials

Set the creature template's `fight` to a kind from `foes.json`. Its ordinary
attacks use the weapon cut or lunge. For an interruptible zone ability, also
set the kind's `special_motion` to a motion with a nonzero wind-up. The zone
advances the ability timer once. The foe samples from the start to the first
cut or release across that interval for both hurt volumes and drawing.
The motion does not apply extra damage. For example, the marksman winds up
`bow-shot` for the crossbow projectile and the enforcer winds up `foe-smash`
for its overhead attack. A bolt wind-up draws the crossbow stock from the
trigger hand toward the supporting hand. Release or interruption restores the
melee weapon. Leave the field out for a foe whose attacks handle their own
effects, such as the brute's heavy ring.

### Saving a running effect

A slot starts its cooldown under the plain ability ID, including when empowered.
The zone checks that ID and duration against the class's kits on character admission
and snapshot restore. The player can have switched weapons since starting it.
Auras can also come from a weapon move, an empowered slot or its combo effect.
Earlier learned abilities still validate for characters saved before the switch.
