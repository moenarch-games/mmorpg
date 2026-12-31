# Greyhaven wildlife

The kit `greyhaven-wildlife` supplies a stag, a doe, a fox, a rabbit, a wild boar, a crow, a duck, a heron and a songbird for Greyhaven's woods, meadows and river ([#667](https://github.com/moritzbrantner/asset-tooling/issues/667)), and the hostile Timber Wolf, Young Boar and Grain Rat's combat clips ([#715](https://github.com/moritzbrantner/asset-tooling/issues/715), [below](#combat-clips-715)), plus three more hostile creatures with the same combat set: a brown bear, a giant cave spider and a marsh lurker ([#722](https://github.com/moritzbrantner/asset-tooling/issues/722), [below](#bear-spider-and-marsh-lurker-722)), and a forest lynx and a marsh adder with their own stalk-and-pounce and warn-and-strike clips ([#778](https://github.com/moritzbrantner/asset-tooling/issues/778), [below](#forest-lynx-and-marsh-adder-778)), and the combat set for the neutral stag and a new highland ram that fight back when threatened ([#782](https://github.com/moritzbrantner/asset-tooling/issues/782), [below](#stag-and-highland-ram-782)), and a territorial badger, a giant river crayfish and a bog toad with the same combat set ([#783](https://github.com/moritzbrantner/asset-tooling/issues/783), [below](#badger-river-crayfish-and-bog-toad-783)), and a giant cave bat that roosts, flies and dives ([#784](https://github.com/moritzbrantner/asset-tooling/issues/784), [below](#cave-bat-784)). It follows the [farm animals](greyhaven-farm-animals.md) exactly: the same conventions, the same recipe shape and the same plain skinned-glTF clip convention mmorpg already loads. The game owns placement, wandering, flight paths, fleeing, collision and everything else about behaviour.

| Key (variant `default`) | Source | Catalog source | Size in metres (W × H × D, idle) | Triangles | Joints | Idle / Walk / Eat / Fly (s) |
| --- | --- | --- | --- | --- | --- | --- |
| `greyhaven.wild.stag` | Quaternius *Ultimate Animated Animals*, `Stag.glb` (CC0-1.0) | `quaternius.ultimate-animated-animals-stag-glb` | 0.90 × 2.00 × 1.70 | 3,667 | 38 | 3.33 / 1.17 / 12.08 / – |
| `greyhaven.wild.doe` | Quaternius *Ultimate Animated Animals*, `Deer.glb` (CC0-1.0) | `quaternius.ultimate-animated-animals-deer-glb` | 0.49 × 1.45 × 1.49 | 2,096 (LOD0) | 46 | 3.33 / 1.17 / 6.00 / – |
| `greyhaven.wild.fox` | Quaternius *Ultimate Animated Animals*, `Fox.glb` (CC0-1.0) | `quaternius.ultimate-animated-animals-fox-glb` | 0.20 × 0.50 × 1.06 | 1,848 | 51 | 3.33 / 1.04 / 2.50 / – |
| `greyhaven.wild.rabbit` | Original, authored by the recipe | – | 0.15 × 0.30 × 0.32 | 618 | 8 | 3.00 / 0.58 / 2.00 / – |
| `greyhaven.wild.boar` | Original, on the [shared quadruped](#bear-and-boar-on-the-shared-quadruped-961) | – | 0.41 × 0.95 × 1.45 | 1,512 | 26 | 4.00 / 1.17 / 3.00 / – |
| `greyhaven.wild.crow` | Original, authored by the recipe | – | 0.17 × 0.30 × 0.47 | 536 | 8 | 3.00 / 0.67 / 2.00 / 0.67 |
| `greyhaven.wild.duck` | Original, authored by the recipe (mallard drake) | – | 0.22 × 0.36 × 0.48 | 580 | 8 | 3.00 / 0.75 / 2.33 / 0.42 |
| `greyhaven.wild.heron` | Original, authored by the recipe (grey heron) | – | 0.21 × 0.95 × 0.74 | 548 | 8 | 4.00 / 1.50 / 2.67 / 1.17 |
| `greyhaven.wild.songbird` | Original, authored by the recipe (robin) | – | 0.11 × 0.17 × 0.24 | 600 | 8 | 2.00 / 0.42 / 1.33 / 0.33 |
| `greyhaven.wild.wolf` | Quaternius *Ultimate Animated Animals*, `Wolf.glb` (CC0-1.0) | `quaternius.ultimate-animated-animals-wolf-glb` | 0.36 × 0.90 × 1.78 | 1,962 | 51 | 3.33 / 1.04 / 2.50 / – |
| `greyhaven.wild.rat` | Quaternius *Easy Enemy*, `Rat.glb` (CC0-1.0) | `quaternius.easy-enemy-rat-glb` | 0.20 × 0.30 × 0.90 | 4,004 | 31 | 2.38 / 1.33 / 2.00 / – |
| `greyhaven.wild.bear` | Original, on the [shared quadruped](#bear-and-boar-on-the-shared-quadruped-961) (brown bear) | – | 0.74 × 1.30 × 2.03 | 1,748 | 26 | 4.00 / 1.33 / 3.00 / – |
| `greyhaven.wild.spider` | Quaternius *Easy Enemy*, `Spider.glb` (CC0-1.0), its shape on the recipe's rig and clips ([#968](#lurker-spider-and-crayfish-and-the-does-coat-968)) | `quaternius.easy-enemy-spider-glb` | 0.97 × 0.45 × 1.45 | 1,412 (LOD0) | 20 | 2.00 / 0.50 / 2.00 / – |
| `greyhaven.wild.marsh-lurker` | Original, modelled by the recipe (newt-like marsh predator, #968) | – | 0.81 × 0.30 × 1.51 | 1,292 (LOD0) | 14 | 3.00 / 1.00 / 2.00 / – |
| `greyhaven.wild.lynx` | Original, on the [shared quadruped](#badger-lynx-and-highland-ram-on-the-shared-quadruped-1298) (Eurasian lynx) | – | 0.27 × 0.80 × 0.87 | 1,228 | 26 | 4.00 / 1.00 / – / – |
| `greyhaven.wild.marsh-adder` | Original, [baked](#bog-toad-cave-bat-and-marsh-adder-1299) (common adder), 1.39 m long | – | 0.40 × 0.19 × 0.42 (coiled) | 613 | 17 | 4.00 (`Idle_Coil_Loop`) / 1.00 (`Slither_Loop`) / – / – |
| `greyhaven.wild.highland-ram` | Original, on the [shared quadruped](#badger-lynx-and-highland-ram-on-the-shared-quadruped-1298) (blackface hill ram) | – | 0.58 × 1.00 × 1.36 | 1,504 | 26 | 4.00 / 1.17 / 3.00 / – |
| `greyhaven.wild.badger` | Original, on the [shared quadruped](#badger-lynx-and-highland-ram-on-the-shared-quadruped-1298) (European badger) | – | 0.38 × 0.35 × 1.10 | 1,052 | 26 | 3.00 / 1.00 / 2.00 / – |
| `greyhaven.wild.river-crayfish` | Original, modelled by the recipe (giant river crayfish, #968) | – | 0.70 × 0.32 × 1.45 | 2,628 (LOD0) | 29 | 2.00 / 1.00 / 2.00 / – |
| `greyhaven.wild.bog-toad` | Original, [baked](#bog-toad-cave-bat-and-marsh-adder-1299) (bog toad) | – | 0.56 × 0.35 × 0.80 | 952 | 14 | 3.00 / 1.17 / 2.00 / – |
| `greyhaven.wild.cave-bat` | Original, [baked](#bog-toad-cave-bat-and-marsh-adder-1299) (giant cave bat), 1.28 m wingspan | – | 1.00 × 0.40 × 0.46 (hovering) | 734 | 26 | 1.00 / – / – / 0.42 |

The numbers are from the builds of 2026-11-16 and, for the wolf, rat and combat clips, 2026-11-17 (the bear, spider and marsh lurker too; the lynx and adder 2026-11-19; the stag's combat clips 2026-11-20, as are the crayfish, toad and cave bat; the badger, lynx and highland ram 2026-12-25; the toad, bat and adder 2026-12-26); the descriptor carries each build's measurements. The packed tar is about 32 MB, mostly sampled animation, which each level of detail carries again (#968).

- **Why these sources.** The stag, doe, fox and wolf come from the same Quaternius pack as the farm cow, horse and donkey and the ambient dog, so they share its rig layout and clip names. The wolf is the same `Wolf.glb` bytes mmorpg vendors, and the rat the Easy Enemy `Rat.glb` it vendors (the ambient rodent's source), kept grey and hostile-sized here. Each has an authored `Eating` clip, shipped as `Eat`. The stag's antlers are a separate mesh parented to its head bone in the source; the recipe binds them to that bone as a second skinned mesh, so the stag is still one skin.
- **The rabbit, boar and birds are original.** No catalogued CC0 Quaternius pack has them. The boar has [its own recipe](#bear-and-boar-on-the-shared-quadruped-961); like the farm goat and chicken, the rabbit and birds are low-poly rigid parts (ellipsoids and tapered tubes, flat-shaded) on a small armature, every vertex weighted fully to one bone, with plain colour materials and scripted loops. The rabbit's `Walk` is one hop and its `Eat` a head-down nibble. Every bird shares one eight-bone rig (body, neck, head, tail, two wings, two legs) and one set of clips: `Idle` looks around, `Walk` steps (the songbird hops), `Eat` pecks, and `Fly` unrolls the folded wings flat, sweeps them out and beats them with the legs tucked back.
- **Sizes.** Heights are life-size at the top of the idle pose, antlers and ears included. The songbird is a little larger than a real robin so it stays visible at Greyhaven's 12 m orbit distance, as the ambient rodent is.

## Combat clips (#715)

The wolf, boar and rat fight players, so they also ship a looping in-place `Run` and five one-shot clips. Attacks have an anticipation, a snap and a recovery so they read at the game camera; `contactSeconds` (in the descriptor) is when the bite, tusks or claws land, for the zone's creature melee. Seconds; contact in brackets.

| Clip | Wolf | Boar | Rat |
| --- | --- | --- | --- |
| `Run` (loop) | 0.54, source `Gallop` | 0.67, bounding gallop | 0.50, source `Rat_Run` |
| `Attack_A` | 0.88 [0.375], bite and shake: source `Attack` re-timed, head shaking the prey after the jaws close | 0.83 [0.375], tusk gore: head drops and weight sinks onto the haunches, then it drives off its planted hind feet and rears, forelegs tucked, as the head rips upward; the forefeet land a stride ahead and step back (#736) | 0.75 [0.417], lunge bite: source `Rat_Attack`, longer recovery |
| `Attack_B` | 1.04 [0.583], leap bite: deeper crouch, the whole body and feet leave the ground, forelegs reach, bite on landing | 1.00 [0.625], charge and toss: forefoot stamps, short charge, full head toss | 1.00 [0.500], claw swipe: rears onto its haunches, rakes down right then left |
| `Hit` | 0.33, source `Idle_HitReact_Left` re-timed, ears flinch | 0.33, jolt back and sideways | 0.33, jolt back |
| `Death` | 1.04, source `Death`: rears, collapses onto its side | 1.33, staggers, forelegs buckle, rolls onto its right side | 1.08, source `Rat_Death`: flips onto its side |
| `Alert` | 0.83, head low, ears flat, two snapping snarls | 0.83, head up with a huff and a tusk shake, forefoot stamp | 0.83, up on its haunches, two hisses |

Every death ends lying still on its side. Clips stay in place: the wolf's leap and the boar's charge move the body over the footprint and come back, and a consumer moves the root itself. The wolf's and rat's source rigs have no jaw bone, so bites and snarls are head, neck and ear motion. The layered clips (`LAYERED` in the recipe) are a source clip re-timed by a piecewise-linear warp, with a scripted additive pose baked onto every frame; the source rigs' feet are separate root-level bones, so a leap or swipe moves them too.

## Lurker, spider and crayfish, and the doe's coat (#968)

The marsh lurker, the giant spider and the river crayfish were stacked ellipsoids and tubes in flat colours, and the doe was white, as her source ships her. They now follow the [creature rule](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md#creatures-and-characters) in [`kits/recipes/wildlife_sculpts.py`](recipes/wildlife_sculpts.py), the recipe's declared input `sculpts`: a simple game mesh, one material, and the detail in the maps of the [shared skinned bake](https://github.com/moritzbrantner/asset-tooling/blob/main/adapters/blender/skinned_bake.py) (input `bake`). The metaball and tube tools that shape the bake sources are the [monsters recipe](greyhaven-monsters.md#how-they-are-made)'s (input `monsters`). The maps are a 512 px base colour, a 512 px tangent-space normal map and a 256 px roughness and metallic map (with occlusion in red on the lurker and spider), as KTX2. The rigs are the old ones: the same armatures, joint names, hierarchy and rest positions, and the same clip names, lengths and contact frames.

| | Marsh lurker | Spider | River crayfish | Doe |
| --- | --- | --- | --- | --- |
| Source | Original: no CC0 newt or salamander (Poly Pizza's are CC-BY) | CC0 Quaternius *Easy Enemy* `Spider.glb` | Original: no CC0 crayfish or lobster (Poly Pizza's are CC-BY) | Her CC0 Quaternius mesh and weights, unchanged |
| Game mesh | 1,292 triangles. One skin of twelve-sided rings along the spine and tail, the four legs grown out of the flanks, webbed paddles for feet; a jaw on its own hinge, eyes, three flat gill plumes a side and the crest and tail fins as low wedges | 1,412 triangles. The body is rings along the source's own, each leg six-sided rings along the rig's leg, closest at the knee; two large eyes, feelers and fangs that swing on their bones | 2,628 triangles. A carapace with a rostrum, six overlapping tail plates with side flaps, the fan, two unlike claws, feelers, mouthparts and jointed legs; each plate rigid on its bone | 2,096 triangles, as the source has them |
| In the maps | From a metaball sculpt that never ships: warts, ribs, muscle, toes and claws, lips and needle teeth, olive mottling, banded tail and legs, an inked orange belly | From the source's own surface, subdivided: every bristle, the two small eyes, banded legs and a pale folium with dark chevrons | From the same plates built finely: knobs, pits, spines, most teeth, the carapace's grooves, worn pale rims | A red deer hind's summer coat: red-brown with a darker spine, a cream throat, belly, inner legs and rump, a dark face and hooves, streaked along the hair |

`Skin` builds the lurker's and spider's meshes: rings of points round a path along the bones, each fitted to the source by a ray (`fitted`), unwrapped as strips while they are built.

**Clips.** The lurker's legs were swung by angle and slid; they are now solved to the ground every frame like the spider's (`lurker_feet`). All three walk and run with an even stance (`even_step`), so a planted foot moves back at one speed instead of easing. The lurker's bite drives off its hind legs and lands on its forefeet, its tail lash stamps the whole body round and lifts the tail over its own hind leg, and its stagger throws up the forefeet and steps back. Where a beast is thrown over or dies (`FALLS`), each frame is measured: the body is lifted out of the ground and let down onto it while it lies there.

**Levels of detail.** All four follow the [kit LOD policy](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/levels-of-detail.md#kit-lod-policy) (#960) through [`scripts/creature-lods.ts`](https://github.com/moritzbrantner/asset-tooling/blob/main/scripts/creature-lods.ts), shared with the monsters: `lod1`, `lod2` and `lod3` are index-only levels at 50, 25 and 10 % that keep the skin, the clips and the textures. `default` is LOD0, and the descriptor gives each chain (`lods`, `lodChain`). The [boar and bear](#bear-and-boar-on-the-shared-quadruped-961) have the same levels; the other animals ship `default` only.

**For consumers.** The mesh, its weights and the clips' poses changed on the same joints, so mmorpg re-records its hurt-track goldens after the release publishes (as with the rat, #953). These four entries have KTX2 textures, tangents and `COLOR_0`, as the monsters do.

For comparison, `bun kits/wildlife-coat.ts --out <directory>` paints and bakes a coat onto the doe's own mesh, rig and clips (`recipes/wildlife_coat.py`, asset-tooling's [creature rule](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md#creatures-and-characters)). It is the pattern for an animal whose mesh is already good; the game does not show it.

## Bear, spider and marsh lurker (#722)

Three more hostile creatures for fights in the woods, caves and marsh, each with the full combat set above, `contactSeconds` on the attacks and `hostile` in the descriptor. Every clip is scripted. The bear has [its own recipe](#bear-and-boar-on-the-shared-quadruped-961); the other two were rigid low-poly parts until [#968](#lurker-spider-and-crayfish-and-the-does-coat-968) and keep those rigs: the spider (20 joints) a cephalothorax, an abdomen, two fangs and eight two-bone legs whose feet a two-bone solve keeps planted while the body rears, lunges or leaps; the marsh lurker (14 joints) a jaw, a three-bone tail and four sprawled legs. Each moves differently: the bear is heavy and slow, the spider skitters, the lurker crawls with a side-to-side wave down its spine. Seconds; contact in brackets.

| Clip | Bear | Spider | Marsh lurker |
| --- | --- | --- | --- |
| `Run` (loop) | 0.75, heavy bounding gallop | 0.42, low skitter | 0.58, fast sprawling crawl |
| `Attack_A` | 0.92 [0.458], paw swipe: rocks back, the right forepaw rises and cocks out, then rakes across as the body twists in, roaring | 0.75 [0.375], fang strike: rears with the forelegs high and the fangs spread, then drops and lunges, forelegs hooking in, fangs driving under the head | 0.75 [0.333], snapping bite: head back and up with the jaw gaping, then a lunge and the jaw slams shut, with a head shake |
| `Attack_B` | 1.42 [0.833], rear-up double slam: rears onto its hind legs roaring with the forepaws up, then slams both down together as it lunges | 1.00 [0.583], leap: deep crouch, jumps forward with the forelegs reaching and every foot off the ground, lands stabbing down with forelegs and fangs | 1.08 [0.583], tail lash: coils with the tail cocked right, then whips the body round so the tail cracks across to the front-left |
| `Hit` | 0.33, jolt back, head flinch | 0.33, jolt back, forelegs up | 0.33, jolt back and roll, jaw open |
| `Death` | 1.50, rears, forelegs buckle, crashes onto its right side | 1.17, twitches, curls its legs in, rolls onto its back with the curled legs up | 1.25, thrashes, rolls belly-up, jaw slack |
| `Alert` | 1.00, head up to sniff, then low with two jaw-popping huffs as both forepaws slap the ground | 0.83, threat display: rears with the forelegs high and spread, fangs flared, swaying | 0.83, rises on its forelegs, jaw gaping in a trembling hiss, tail raised and lashing |

Unlike the others, the spider and marsh lurker die on their backs. Feet and bodies stay within a few centimetres of the ground through every clip; the bear's leap-free slam moves the body forward over its hind feet and back.

## Forest lynx and marsh adder (#778)

The first two new species toward mmorpg's wider set of opponents ([mmorpg#989](https://github.com/moritzbrantner/mmorpg/issues/989), [mmorpg#990](https://github.com/moritzbrantner/mmorpg/issues/990)). Both are `hostile`, but each has its own clip set (the descriptor's `clips.species`) instead of `Eat` and the combat clips above. The only catalogued CC0 cat is the Animal Pack Vol.2 house cat (`Idle` and `Walk` only, a long tail and domestic proportions), and there is no catalogued snake, so both are original, every clip scripted. Seconds; contact in brackets.

**Forest lynx**: its body, rig and clips were replaced in [#1298](#badger-lynx-and-highland-ram-on-the-shared-quadruped-1298); the clip set is the same.

| Clip | Seconds | Motion |
| --- | --- | --- |
| `Idle` (loop) | 4.00 | Breathes, looks left then right, flicks an ear and the tail |
| `Walk` (loop) | 1.00 | A cat's lateral-sequence walk; `travelSpeed` 0.59 m/s |
| `Run` (loop) | 0.42 | Rotary gallop, the spine gathering and stretching, a suspension after the forepaws leave; `travelSpeed` 2.94 m/s |
| `Crouch_Stalk_Loop` (loop) | 1.50 | Belly low, head level and forward, ears pricked, a slow deliberate stalk; `travelSpeed` 0.21 m/s |
| `Pounce_Windup` | 0.50 | Sinks back onto its haunches with the chest low and eyes fixed ahead, treads its hind paws under itself and wiggles its rump; ends loaded |
| `Pounce_Lunge` | 0.50 [0.333] | Springs off its hind paws at 0.125 s, flies with the forelegs reaching and the jaw open, and strikes down with both forepaws and the bite at the contact, landing its hind paws far back. `rootTravel`: the consumer moves the root 1.37 m in a straight line from 0.125 s to the contact |
| `Pounce_Recover` | 0.83 | Exposed: stays stretched low over the catch with its head down, shaking it, broadside, then gathers its hind paws forward one at a time and rises back into the idle stance |
| `Hit` | 0.33 | Jolts back, head and ears flinch, a snarl; paws planted |
| `Death` | 1.33 | Flinches with a snarl, the hind legs buckle, rolls onto its right side with the lower legs folding in; lies still |

The three pounce clips chain: each ends in the next one's first pose (the build fails over a 5 mm step), and `Pounce_Recover` ends in the idle stance.

**Marsh adder** (17 joints): a stout 1.39 m viper; its body was replaced in [#1299](#bog-toad-cave-bat-and-marsh-adder-1299). Its spine is fourteen equal bones, each ring of the body weighted between its two nearest. The spine is posed every frame from joint positions, the first bone by a look-at frame and every later one by parallel transport, so the coil or the death roll never flips the pattern.

| Clip | Seconds | Motion |
| --- | --- | --- |
| `Idle_Coil_Loop` (loop) | 4.00 | Coiled flat, rings a body's width apart, the neck raised from the inner ring holding the head over the coil; looks aside, flicks its tongue |
| `Slither_Loop` (loop) | 1.00 | Lateral undulation: the body slides along one fixed sine path, so with the root moving at `travelSpeed` 0.46 m/s (a wavelength per loop) every part of it follows the path the head took |
| `Warn_Hiss_Loop` (loop) | 1.33 | The forebody raised 0.2 m in an S, head level, the rest lying in a loose S behind; sways and hisses with the jaw gaping, tongue flicking |
| `Strike` | 0.42 [0.208] | Cocks back for two frames, then the S whips straight: the head shoots about half a metre forward and down with the jaw gaping 70° and bites at the contact. The body behind the eighth joint does not move |
| `Strike_Recover` | 0.83 | Exposed: lies stretched out with its head down for a quarter second, then slowly draws the S back up into the warning posture |
| `Hit` | 0.33 | Kinks sideways, jaw open, the S jolting up |
| `Death` | 1.25 | Writhes, straightens, rolls belly-up along its length and goes limp |

`Warn_Hiss_Loop`, `Strike` and `Strike_Recover` chain the same way. The adder is authored at life size (scale 1); the descriptor gives its `length`, and its rest and move clips (`restClip`, `moveClip`) are `Idle_Coil_Loop` and `Slither_Loop`, which the build uses for the idle bounds and the in-place check.

Measured on the release GLBs with the root motion added back ([`review/greyhaven-creatures-778/check.py`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-creatures-778/check.py)): the adder's spine strays at most 1.5 cm from its neck's path while slithering; its body never comes closer to itself than 5 cm beyond touching; and nothing sinks more than 1 cm below the ground.

## Stag and highland ram (#782)

The stag ([mmorpg#997](https://github.com/moritzbrantner/mmorpg/issues/997)) and the highland ram ([mmorpg#999](https://github.com/moritzbrantner/mmorpg/issues/999)) are neutral (`hostile` false) but fight when threatened, so both carry the combat clips above and the descriptor marks them `combat` (true for every creature with the combat set). Seconds; contact in brackets.

**Stag.** The source `Stag.glb`, its `Idle`, `Walk` and `Eat` and its model unchanged. `Run` is the source `Gallop`; every other combat clip is layered on a source clip. The source rig's hooves are root-level IK bones the legs are only baked to, so the recipe re-solves each leg's two lower bones onto its hoof every frame (`solve_legs`, `STAG_LEGS`): the body and hooves move freely and a planted hoof stays planted. The source clips are sampled over the rest pose, so a bone one leaves unkeyed (the IK hooves in `Idle`) rests there instead of keeping the previous sample. `Attack_A`'s warp blends three source clips (`Idle`, then `Gallop`, then `Idle`).

The attacks, `Alert` and `Hit` were reworked in [#804](https://github.com/moritzbrantner/asset-tooling/issues/804) to the combat animation bar: the hind legs and hips drive, a readable wind-up then a much faster strike with a held contact and follow-through, hooves planted except where they step (lifted), antlers clear of the body, and each recovers into the same alert stance (`stag_stance`: weight a little back, neck raised, antlers presented, tail flagged) rather than idle.

| Clip | Seconds | Motion |
| --- | --- | --- |
| `Run` (loop) | 0.50 | Source `Gallop` |
| `Alert` | 1.00 | The head snaps up high in alarm and the tail flags; the right forefoot lifts and stamps hard twice, the weight dropping onto it each time; a snorting head toss; the alert stance |
| `Attack_A` | 1.33 [0.625] | Lowered-antler charge: the weight rocks back and down onto the haunches as the antlers drop at the threat and the right forefoot paws twice; a lowered-head gallop in place; the hind legs drive out behind as the body lunges forward and down and the antlers ram in at the contact on braced forefeet; a hard upward hook as the body rides up over the planted hooves; the forefeet then the hind feet step back under it, a head shake, the alert stance. `rootTravel`: the consumer moves the root 2.0 m from 0.333 s to the contact |
| `Attack_B` | 1.08 [0.542] | Rearing antler swipe: sinks onto the haunches with the head cocked right, rears about the hips with the forelegs tucked, then drops and twists left, raking the lowered antlers down and across the front; the contact as the forefeet land braced ahead; follow-through, the forefeet step back, the alert stance. In place |
| `Hit` | 0.50 | Source `Idle_HitReact_Left` with the whole body jolted back and away, the head and antlers snapping up and aside, the right hind hoof stepping back to catch the weight; the alert stance |
| `Death` | 1.08 | Source `Death`, the head turned as it lands so the antlers lie on the ground beside the neck, clear of the body, body and hooves lifted out of the ground the source sinks them into |

**Highland ram**: a blackface hill ram, stout and low under a cream fleece, with a black face and legs and heavy ringed horns. Its body, rig and clips were replaced in [#1298](#badger-lynx-and-highland-ram-on-the-shared-quadruped-1298). The farm goats do not fight.

| Clip | Seconds | Motion |
| --- | --- | --- |
| `Idle` (loop) | 4.00 | Chews the cud, looks slowly round, flicks its tail |
| `Walk` (loop) | 1.17 | Four-beat walk |
| `Eat` (loop) | 3.00 | Head down in the grass, cropping in short tugs |
| `Run` (loop) | 0.58 | Bounding gallop |
| `Alert` | 1.00 | The warning: head lowered to present the horns, weight back, the right forefoot stamps twice and the left once, a snort shakes the head |
| `Attack_A` | 0.92 [0.458] | Rear and butt: rocks back and rears onto its hind legs, forelegs tucked, then throws its whole weight forward and down so the horns smash in, forefeet landing braced a stride ahead; shakes it off and steps back |
| `Attack_B` | 1.25 [0.542] | Short charge: head lowered and a forefoot scrape, a bounding rush in place, the head driven in at the contact with the forelegs braced and the hind legs thrust out, a rebound and an exposed, dazed head-shaking recovery. `rootTravel`: the consumer moves the root 1.6 m from 0.25 s to the contact |
| `Hit` | 0.33 | Jolts back, head flinches up and aside |
| `Death` | 1.33 | Staggers, the forelegs buckle, a heavy roll onto its right side; lies still |

**Organic surface.** The stag follows [#779](https://github.com/moritzbrantner/asset-tooling/issues/779)'s direction rather than plain colour: each coat and antler material multiplies its colour by a small tileable greyscale detail texture the recipe generates (`ORGANIC`, 128 × 128 PNG, glTF `baseColorTexture` times `baseColorFactor`), with roughness 0.6–0.95 and metallic 0: short streaked hair and grooved antlers. The meshes are box-projected at the shipped size. The rest of the wildlife has followed since ([below](#organic-surface-779)).

Measured on the release GLBs ([`review/greyhaven-wildlife-782/check.py`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-wildlife-782/check.py)): nothing of the stag's combat clips more than 3.4 cm (in `Attack_A`'s gallop; the source `Gallop` itself dips 3.8 cm; #804), and the dead stag rests on the ground. Review sheets are in [`review/greyhaven-wildlife-782/`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-wildlife-782/), the reworked stag clips' in [`review/greyhaven-wildlife-804/`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-wildlife-804/).

## Badger, river crayfish and bog toad (#783)

Three grounded fighters for mmorpg's [badger at Millbrook](https://github.com/moritzbrantner/mmorpg/issues/998), [crayfish at Fenwater](https://github.com/moritzbrantner/mmorpg/issues/996) and [bog toad in the wetlands](https://github.com/moritzbrantner/mmorpg/issues/1000), each with `Idle`, `Walk`, `Eat` and the full combat set. The badger is neutral and fights when threatened (`hostile` false, `combat` true, like the stag); the crayfish and toad are `hostile`. No catalogued CC0 source has any of them, so all three are original like the bear: rigid parts on a small armature, every clip scripted, with the [organic surface](#organic-surface-779) from the start. Projectiles, slows, facing rules and placement are the game's. Seconds; contact in brackets.

**Badger**: its body, rig and clips were replaced in [#1298](#badger-lynx-and-highland-ram-on-the-shared-quadruped-1298). Since then `Attack_A` is the claw and `Attack_B` the bite, the order mmorpg's flurry plays and measures them in.

| Clip | Seconds | Motion |
| --- | --- | --- |
| `Idle` (loop) | 3.00 | Snuffles, the striped head swinging low from side to side |
| `Walk` (loop) | 1.00 | A rolling waddle, head low |
| `Eat` (loop) | 2.00 | Digs: snout at the earth, the forepaws scraping it back in turn |
| `Run` (loop) | 0.50 | A scurrying bound |
| `Alert` | 1.00 | The defensive crouch: drops low on its haunches, head low and forward, growling with the jaw open; bluffs forward twice, stamping both forepaws, and holds its ground |
| `Attack_A` | 0.67 [0.292] | Claw rake: sits back on its haunches as the right paw comes up and out, then the forehand twists in behind the claws as they rake across and down |
| `Attack_B` | 0.92 [0.458] | Lunging bite: rears back off both forepaws with the jaw gaping, then the hind legs drive the body forward and down and the jaw snaps shut; worries the hold and backs off |
| `Hit` | 0.33 | Jolts back, head flinching, jaw open |
| `Death` | 1.33 | A last snarl, the legs buckle and it rolls heavily onto its right side |

**Giant river crayfish** (29 joints; remodelled in [#968](#lurker-spider-and-crayfish-and-the-does-coat-968)): a broad, dull olive-brown carapace with a cervical groove and median ridge, a segmented tail with side plates and the tail fan, long whip antennae, rust-red chitin claws with pale tips and four pairs of walking legs. The claws differ: the right is a heavy crusher (1.6 times the base size), the left a slimmer cutter with longer fingers (1.1); on each the outer finger (`Finger`) opens. The walking legs are solved to their feet each frame (the spider's solve, shared as `solve_feet`), so planted feet stay planted and each foot swings out to the side as it steps.

| Clip | Seconds | Motion |
| --- | --- | --- |
| `Idle` (loop) | 2.00 | Antennae sweeping, the claws opening and closing slowly |
| `Walk` (loop) | 1.00 | Alternating legs, each swung forward and out as it lifts; the body rolls |
| `Eat` (loop) | 2.00 | Each claw in turn tears at the riverbed and lifts a morsel to the mouthparts |
| `Run` (loop) | 0.50 | Fast scuttle, body low, claws tucked |
| `Alert` | 1.00 | The warning: both claws lift high and wide with the fingers gaping, the body rears on its legs and the raised claws tremble |
| `Attack_A` | 1.25 [0.750] | The committed pinch: a slow warning lift of both claws, held trembling for a quarter second (0.42 to 0.62 s), then a lunge in which the crusher drives down and in and slams shut, a yank, and it lets go |
| `Attack_B` | 1.00 [0.500] | Scissor clamp: both claws swing out wide, fingers open, then sweep in together and clamp across the front as the body surges and twists |
| `Hit` | 0.33 | Jolts back, claws flinching up, tail flicking up |
| `Death` | 1.25 | Claws flail, legs curl in, rolls onto its back, claws splayed |

**Bog toad** (14 joints): broad and squat; its body was replaced in [#1299](#bog-toad-cave-bat-and-marsh-adder-1299). The throat pouch (`Throat`) is the one bone keyed with scale: it pumps as the toad breathes and swells before the spit. The arms are solved to the hands and the hind legs, folded alongside the body, to the ankles, with the hind feet kept flat on the ground.

| Clip | Seconds | Motion |
| --- | --- | --- |
| `Idle` (loop) | 3.00 | Sits breathing, the throat pumping, turns its head |
| `Walk` (loop) | 1.17 | A toad's crawl on diagonal pairs, the body swinging side to side |
| `Eat` (loop) | 2.00 | Snaps at a fly on the ground and gulps it, the throat bulging |
| `Run` (loop) | 0.58 | One hop per loop in place: crouch, push off the hind legs, flight, landing on the forelegs |
| `Alert` | 1.00 | The defensive puff: rises stiff-legged, tips forward to present the glands, the throat inflated, swaying |
| `Attack_A` | 1.00 [0.542] | The spit: draws back on its haunches with the head tipped up and the throat swelling in pumps, then snaps forward with the jaw gaping as the glob leaves at the contact and the throat empties |
| `Attack_B` | 1.00 [0.583] | The hop-bite: a crouch, a short hop and the jaw snapping on the landing. `rootTravel`: the consumer moves the root 0.6 m from 0.25 s to the contact |
| `Hit` | 0.33 | Jolts back, head up, jaw open |
| `Death` | 1.25 | Puffs up, convulses, rolls belly-up and goes limp |

Measured on the built GLBs ([`review/greyhaven-wildlife-783/check.py`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-wildlife-783/check.py)): nothing sinks more than 3 cm below the ground in any clip (the toad's crawl and death roll), and each dead animal rests on the ground. Review sheets are in [`review/greyhaven-wildlife-783/`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-wildlife-783/).

## Cave bat (#784)

A giant cave bat for mmorpg's bounded aerial encounter in Greyfang Cave ([mmorpg#995](https://github.com/moritzbrantner/mmorpg/issues/995)): `hostile`, with its own clip set (`clips.species`). No catalogued CC0 source has a bat, so it is original, authored at life size (scale 1), 1.28 m across the wings, each an arm, a forearm and three digits (26 joints). Its body was replaced in [#1299](#bog-toad-cave-bat-and-marsh-adder-1299). The membrane is one thin double-sided sheet a side, every vertex weighted between the bones it lies between. Linear skinning cannot carry the wide plagiopatagium through a 140° fold, so four helper bones per wing (`Mem1`–`Mem4`, `BAT_MEMBRANE`) sit inside it and are posed every frame where the posed arm, forearm, fifth digit and ankle put that spot of the sheet: the membrane stretches open in flight and folds flat against the flank at the roost. A fold is a blend toward a folded frame per wing bone (`BAT_FOLDED`): the arm back and down, the forearm forward along the side and the digits laid back along it.

**Origin.** The game moves the bat through the air, so unlike every other animal its origin is its centre (the Body bone), not the ground, and every clip is posed in place around it. The descriptor's `flight` gives what the consumer needs to place it: `origin` `body`, `gripHeight` (0.17 m: in `Perch` it hangs from its toes this far above the origin, so the roost point is the origin plus that), `groundHeight` (0.06 m: once the dead bat lies still the origin is this far above the ground), `landSeconds` (0.583: when the falling dead bat reaches the ground) and `wingspan` (1.28 m, the widest `Fly` frame). The collision box is around the hovering `Idle` (its `restClip`; `moveClip` is `Fly`). Flight paths, the dive line, wall and ceiling clearance and hits are the game's.

| Clip | Seconds | Motion |
| --- | --- | --- |
| `Perch` (loop) | 4.00 | Hangs head down from its toes, wings folded flat and wrapped round the body, tail tucked; lifts its head and looks round, flicks its ears, and once a loop half opens the left wing in a stretch |
| `Launch` | 0.67 | Lets go and drops head first, the wings snapping open as it swings out of the drop with one hard downstroke into level flight; ends in `Fly`'s first pose |
| `Idle` (loop) | 1.00 | Hovers on the spot, body tipped up, the wings sculling forward and back, head level and looking round |
| `Fly` (loop) | 0.42 | A bat's wingbeat: the extended wings sweep down and forward, then flex at the elbow and wrist and rise up and back; the body lifts on each downstroke, the legs trail |
| `Dive_Windup` | 0.50 | The telegraph: one big flaring stroke up into an upright hover facing the target, wings spread wide and forward round it, ears pinned and jaw gaping in a trembling hiss held for a fifth of a second; then it tips nose-down and half-folds the wings back, loaded |
| `Dive_Contact` | 0.50 [0.333] | One hard downstroke drives it off, then the wings sweep back tight and the head stretches out as it stoops; at the contact the wings fling open forward round the target, the body pitches up, the feet rake forward and the jaw snaps shut; one braking downstroke follows. `rootTravel`: the consumer moves the root 2.4 m along its dive line from 0 s to the contact (posed for a descent of about 35°) |
| `Dive_Recover` | 0.83 | Exposed: two heavy, labouring wingbeats, sinking on the first and shaking its head after the bite, before it climbs back into `Fly`'s first pose |
| `Land` | 0.67 | Flares nose-up and brakes with the wings thrown forward, swings its feet up to the roost in a backward half cartwheel and folds its wings round itself; ends in `Perch`'s first pose |
| `Hit` | 0.33 | Jolts back and rolls, the wings buckling up, head flinching, jaw open; back to `Fly`'s first pose |
| `Death` | 1.25 | A jolt and a shriek, the wings crumple and flail as it tumbles over once and falls; it lands belly-down at `landSeconds` with the wings spread askew, bounces, a last twitch of the left wing, and lies still |

`Dive_Windup`, `Dive_Contact` and `Dive_Recover` chain, as do `Perch` → `Launch` → `Fly` → `Land` → `Perch`. Measured on the built GLB: the dead bat lies with its belly and wing tips on the ground (the lowest wing tip 7 mm below the belly), and in `Perch` its grip point is where its toes and the folded wing tips end. Review sheets at the game camera, with the consumer's flight path added back, are in [`review/greyhaven-wildlife-784/`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-wildlife-784/).

## Hit reactions (#945)

The six beasts mmorpg fights (#889) also carry the hit reactions its zone plays (mmorpg #1627): `hit_flinch_left` and `hit_flinch_right` from a blow on the beast's own left or right, `hit_stagger` from a critical blow and `hit_knockback`, a forced move that throws it down. Each is one-shot, in place and ends on the beast's idle stance, so the clip's length includes its settle and a consumer may blend straight into `Idle`. The flinch recoils away from the blow: the body is shoved off its planted feet and rolls away, the head whips away and tosses, the struck side's foreleg (the spider's legs, the lurker's limbs) buckles up. The stagger is driven back off its forefeet with the head snapped up, slams down, sways with its head shaking and steps back to where it stood. The knockback throws the beast onto its side (the spider and marsh lurker onto their backs, legs flailing), holds it down, then it scrambles up front first and shakes itself off. Its body stays over its footprint throughout (at most about half its width aside while it lies), so a hurt track measured from the clip follows it; the head is lowest while it lies and back at standing height when it is up.

Seconds at 24 fps, with mmorpg's 60 Hz ticks in brackets (the humanoid's are flinch 34, stagger 51, knockback 59 ticks). Every beast shares one timeline, stretched: the flinch peaks at about a seventh of its length, the knockback lies down from a quarter to half its length and stands again at about 70 %. The bear is heavy and slow, the rat and spider quick.

| Beast | `hit_flinch_left` / `_right` | `hit_stagger` | `hit_knockback` | Built from |
| --- | --- | --- | --- | --- |
| Wolf | 0.583 [35] | 0.917 [55] | 1.25 [75] | the source's `Idle_HitReact_Right` / `_Left` re-timed (its "Right" recoils to the wolf's right, answering a blow from the left), `Idle`, and `Death` up to where it lies, blended back into `Idle`; each with a scripted layer |
| Rat | 0.5 [30] | 0.833 [50] | 1.083 [65] | `Rat_Idle`, and `Rat_Death` blended back into `Rat_Idle`, each with a scripted layer, sampled over the idle stance the older clips leave since `Rat_Idle` keys neither the hips, shoulders and head nor the feet (#953); its flinch is a startled jump away from the blow, the trunk flung up and aside and the struck forefoot lifted |
| Boar | 0.583 [35] | 0.917 [55] | 1.25 [75] | baked from the [constraint layer](#bear-and-boar-on-the-shared-quadruped-961) |
| Bear | 0.667 [40] | 1.083 [65] | 1.417 [85] | baked from the constraint layer |
| Spider | 0.5 [30] | 0.833 [50] | 1.167 [70] | scripted; feet planted by the solve but in the knockback, which flips it onto its back |
| Marsh lurker | 0.583 [35] | 0.917 [55] | 1.25 [75] | scripted; the knockback flips it belly-up |

The descriptor lists them under `clips.reactions` (`clips`, the `animals` that carry them) and in `oneShot`; each beast's `clips` carries their `seconds`. The names are mmorpg's; the GLB export orders clips by name ignoring case, so they sit between `Hit` and `Idle`, and every older clip, the meshes, skin and materials stay as they were. Review strips are in [`review/greyhaven-wildlife-945/`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-wildlife-945/).

## Bear and boar on the shared quadruped (#961)

The boar and the bear are the pilot of the [creature rule](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md#creatures-and-characters): a simple mesh built on its skeleton, with the fur in the maps. They are their own recipe, [`wildlife_beasts.py`](recipes/wildlife_beasts.py), over two shared Python inputs: [`quadruped.py`](https://github.com/moritzbrantner/asset-tooling/blob/main/adapters/blender/quadruped.py) (the rig, the clip bake, the mesh builder) and [`skinned_bake.py`](https://github.com/moritzbrantner/asset-tooling/blob/main/adapters/blender/skinned_bake.py) (the paint and the maps).

**One skeleton for both** (26 joints, one root, no bone scale). Joint names mmorpg measures are kept: `Body`, `Head`, `Jaw`, `Tail`, `Leg*` and `Shin*` with each shin under its leg. `Body`, `Head`, `Jaw` (the bear's) and the four `Leg*` rest exactly where they always did, and each `Shin*` at its old height; the hind ones and the bear's front ones moved 5 to 10 cm forward or back, because a straight leg gives inverse kinematics no side to bend to. New are `Spine`, `Chest`, `Neck`, `EarL`/`EarR`, `Tail2`, and per leg a `Shoulder*` above and a `Paw*` below. The boar gained the `Jaw`.

**A clip keys only the body, the head's aim, the tail, the jaw and the four feet.** Stock Blender constraints do the rest and are baked away with Bake Action (visual keying):

| Constraint | On | Does |
| --- | --- | --- |
| Inverse Kinematics, pole target, hinge | `Shin*` (two bones) | puts each ankle on its foot target |
| Copy Rotation | `Paw*` | keeps the sole flat, or tips it |
| Transformation (two) | `Shoulder*` | swings the shoulder or hip after its foot |
| Damped Track | `Head` | aims the head, with the neck taking 45 % of the turn |
| Copy Rotation | `Tail2` | the tail's tip follows its base |

Where a planted foot is out of reach the bake lowers the body until it is not, and a body that lies down is set on the ground.

**The build fails** when, in any clip, a planted foot slides over 1 mm (measured: 0.07 mm at most), a joint's turn changes by over 30° from one frame to the next (60° in a strike, a gallop, a hit or a fall), a loop does not close or the animal sinks over 25 mm into the ground. In `Walk` and `Run` a planted foot runs backward at `travelSpeed`, so the feet stand still when the consumer moves the root at that speed.

**The mesh** is lofted along the bones: 16 vertices round the trunk, each leg grown from a patch of its flank with three loops at each major joint, smooth weights on at most four influences, mirrored. What is over 5 cm is geometry: ears, tusks, the boar's crest and tassel, the bear's cheek ruff and front claws; its back is the plain coat, with no locks standing up from it (owner, 2026-12-24). A `shag` offset roughens the bear's outline without a triangle more.

**One material, one atlas each**: 512 px colour and tangent-space normal, 256 px occlusion, roughness and metallic. Both halves share their texels. The colour alone carries the coat, the baked occlusion and light from above and the pattern, so the animal reads without its normal map.

| | Boar | Bear |
| --- | --- | --- |
| Triangles (`default`, `lod1`, `lod2`, `lod3`) | 1,512, 756, 375, 151 | 1,748, 874, 436, 172 |
| `Walk`, `Run` `travelSpeed` (m/s) | 0.46, 2.24 | 0.64, 3.02 |

Clip names, lengths and contact times did not change; the clips themselves are new. To change one, edit its function in the recipe (one `Pose` per frame). Another quadruped is another entry in `BEASTS`: its joint positions, body sections and coat, with the shared clips scaled by its `size`.

```sh
<blender> -b --factory-startup -P scripts/review-creature.py -- --out sheet.png before.glb after.glb   # game camera, close, no normal map, wireframe
<blender> -b --factory-startup -P scripts/review-creature.py -- --out clips.png --strips 10 after.glb  # every clip as a strip
```

## Badger, lynx and highland ram on the shared quadruped (#1298)

The badger, the lynx and the highland ram follow the [boar and bear](#bear-and-boar-on-the-shared-quadruped-961): three more entries in [`wildlife_beasts.py`](recipes/wildlife_beasts.py) over the same skeleton, constraint layer, checks, mesh builder and maps. Each replaces rigid parts in six or seven flat colours with one mesh, one material and one atlas.

| | Badger | Lynx | Highland ram |
| --- | --- | --- | --- |
| Triangles (`default`, `lod1`, `lod2`, `lod3`) | 1,052, 526, 262, 105 | 1,228, 614, 306, 122 | 1,504, 752, 376, 149 |
| Before | 1,632 | 2,482 | 4,112 |
| `Walk`, `Run` `travelSpeed` (m/s) | 0.22, 1.34 | 0.59, 2.94 (0.21 in `Crouch_Stalk_Loop`) | 0.52, 2.63 |

- **Badger**: a low wedge, broadest over the haunches. The grizzled coat, black belly and legs, the head stripes, the eyes and the hind claws are painted; the ears, the tail and the four long digging claws of each forepaw are geometry.
- **Lynx**: a short body on tall legs, the cheek ruff part of the head's outline. The spots, the barred ruff and the toes are painted. The black ear tufts are the ears' own drawn-out tips, not hair. Its root joint is named `Hips`, as mmorpg knows it (`names` in the recipe).
- **Highland ram**: a deep barrel of fleece whose curls are in the maps, a bare black face with a pale muzzle, and two horns of six-sided rings, their growth rings painted. Nothing stands up along any of the three backs.

**Joints mmorpg measures** keep their names: `Body` (the lynx's `Hips` and `Chest`), `Neck`, `Head`, `Jaw`, `EarL`/`EarR`, `Tail`, `Leg*`, `Shin*` and `Paw*`. In the recipe's own metres `Body`, `Neck`, `Head`, `Leg*` and the shipped `Jaw`s rest exactly where they did, and all the lynx's legs do; the badger's and ram's `Shin*` moved 2 to 9 cm forward or back so the leg has a side to bend to. In the file the badger is 1.6 % larger and the ram 3.6 %, because the ears and horns are now their highest points, and the badger stands 4 cm further forward over its footprint, whose centre moved with the tail. New on the ram are the `Jaw`, `EarL`/`EarR` and `Paw*`: its shin now ends at the ankle.

**The travelling clips** name how far the consumer moves the root as before: the pounce 1.37 m, the ram's charge 1.6 m, over the same frames. Clip names, lengths and contact times did not change. The build also fails when one clip of the lynx's pounce does not begin where the one before it ends.

## Bog toad, cave bat and marsh adder (#1299)

The last three hostile beasts made of rigid parts now have one mesh, one material and one atlas each: a 512 px colour map, a 512 px tangent-space normal map and a 256 px map of occlusion, roughness and metallic. [`wildlife_bodies.py`](recipes/wildlife_bodies.py), the recipe's declared input `bodies`, builds them.

| | Bog toad | Cave bat | Marsh adder |
| --- | --- | --- | --- |
| Triangles (`default`, `lod1`, `lod2`, `lod3`) | 952, 476, 238, 94 | 734, 366, 183, 72 | 613, 306, 152, 60 |
| Before | 2,256 | 1,940 | 2,686 |
| Geometry | Twelve-sided rings from the snout to the rump, the parotoid glands raised in them; a jaw whose underside is the throat pouch; two eyes; each leg one skin from the flank over the folded knee to a flat, toed foot | Ten-sided rings from the muzzle to the rump, a jaw, cupped ears, five-sided arms, thin legs, and per side one welded membrane sheet, unwrapped flat as it lies spread | Eight-sided rings, two to a bone, run through into the broad head; a jaw and a forked ribbon of a tongue |
| In the maps | Warts, dark blotches, the pale line down the back, lids and flat pupils, barred legs, webbing, the cream belly | Tufts of fur, the dark mantle and pale ruff, eyes, nose-leaf and fangs, the finger bones, veins and wrinkles of the wings | Keeled scales, the zigzag, the flank spots, the crown's V, the eye stripe, slit pupils, the belly's plates, the fangs |

**Mesh first.** The game mesh is authored along the bones, each ring with its weights, and unwrapped as it is built (`Skin`, from `wildlife_sculpts.py`). A subdivided copy, rounded between its vertices, is raised and painted as the bake source. Occlusion is cast against the whole animal, so a limb shades the flank it lies on.

**What fits from the shared quadruped, and what does not.** The [bake](https://github.com/moritzbrantner/asset-tooling/blob/main/adapters/blender/skinned_bake.py) fits all three unchanged. The 26-joint skeleton, its constraint layer and its mesh builder ([`quadruped.py`](https://github.com/moritzbrantner/asset-tooling/blob/main/adapters/blender/quadruped.py)) do not: they need a walking animal with a four-joint leg, and none of these is one. The three keep their own rigs and controls: the toad's hands and ankles are planted by the two-bone solve the spider uses, the adder's spine is laid along a path and the bat's helper bones follow its wing.

**CC0 sources.** The Quaternius *Easy Enemy* pack has a frog (4,920 triangles, a long-legged tree frog standing up) and a snake (1,618 triangles, a short upright cobra). Neither has a toad's or a viper's shape, and both would need a new mesh to fit the rigs mmorpg measures. No CC0 bat was found.

**Clips.** Names, lengths, contact frames and root travel are the old ones.

- Toad: `Walk` keeps each standing foot at one even speed. `Attack_A` sinks back with its hands dragged in, then throws the body forward over hands that slap down ahead. The elbows bend outward instead of up. The dead toad is measured onto the ground each frame (`FALLS`). The pouch swells down and out rather than evenly.
- Adder: the raised neck is a round S; it used to break almost at a right angle behind the head.
- Bat: the poses are unchanged; the membrane now also reaches the flank.

**For consumers.** Joint names, order, hierarchy and rest positions in the recipe's own metres are the same. The toad is still scaled to 0.35 m, which makes it 0.9 % larger in the file because its highest point sits a little lower. The adder and the bat ship at life size as before.

## Organic surface (#779)

The animals used to read as shaped metal at the game camera ([#779](https://github.com/moritzbrantner/asset-tooling/issues/779)). Read from the shipped GLBs, two things caused it:

- **Metallic sources.** The Quaternius wolf, doe, fox and rat (and two stag materials, among them its main coat) passed the sources' metallic 0.4 and roughness 0.415 straight through, which a PBR renderer with image-based lighting draws as dull metal. No wildlife material was empty (the farm pig's and sheep's cause, #781).
- **Flat, faceted solids.** The authored animals were metallic 0 but one flat colour per material on flat-shaded low-poly ellipsoids and tubes, so every facet caught the light like a polished plate.

`ORGANIC` lists every material of every animal but the twelve baked ones ([#961](#bear-and-boar-on-the-shared-quadruped-961), [#1298](#badger-lynx-and-highland-ram-on-the-shared-quadruped-1298), [#968](#lurker-spider-and-crayfish-and-the-does-coat-968), [#1299](#bog-toad-cave-bat-and-marsh-adder-1299)): metallic 0, roughness 0.2 (eyes) to 0.95, and a detail texture on each coat, skin and feather material. The textures are generated by the recipe (128 × 128 PNG, glTF `baseColorTexture` times `baseColorFactor`, box-projected UVs in metres) and shared by kind, so the bundle carries each once: streaked `hair` (wolf, fox, stag, rat, rabbit), `antler`, mottled `skin` (the rat's and rabbit's bare skin, bird legs) and the birds' overlapping `feather` rows. Markings stay in their own materials (the wolf's and fox's pale undersides). The authored animals shade smooth below 75° creases, keeping tube caps sharp. Geometry, rigs, clips, contact timing and collision boxes are unchanged.

## Conventions

- Metres, +Y up, right-handed. The head faces **+Z**. The origin is the centre of the idle footprint on the ground (y = 0), but for the cave bat, whose origin is its centre ([`flight`](#cave-bat-784)).
- One root node per GLB, named by the key. It carries the uniform scale and turn.
- **In-place** clips: `Idle`, `Walk` and `Eat` on every animal, `Fly` on the four birds and the [combat clips](#combat-clips-715) on the wolf, boar, rat, bear, spider, marsh lurker, stag, highland ram, badger, river crayfish and bog toad, and the [lynx's and adder's own sets](#forest-lynx-and-marsh-adder-778) and the [bat's](#cave-bat-784), and the [hit reactions](#hit-reactions-945) on the wolf, rat, boar, bear, spider and marsh lurker (the walk's measured travel is below 1 mm). Every clip loops except the one-shot `Attack_A`, `Attack_B`, `Hit`, `Death`, `Alert`, `Pounce_Windup`, `Pounce_Lunge`, `Pounce_Recover`, `Strike`, `Strike_Recover`, `Launch`, `Land`, `Dive_Windup`, `Dive_Contact`, `Dive_Recover` and the four `hit_` reactions. Where a clip travels, the descriptor says how the consumer moves the root: `travelSpeed` (m/s) on a gait, `rootTravel` (metres, from `startSeconds` to `endSeconds`) on the pounce, the stag's and ram's charges, the toad's hop and the bat's dive. `Fly` is posed at standing height; a consumer lifts the root into the air, moves it itself and may speed up the walk to match its pace.

## Build

```sh
git lfs pull --include="assets/canonical/quaternius.ultimate-animated-animals-*/**,assets/canonical/quaternius.easy-enemy-*/**"
ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-wildlife.ts
```

[`kits/greyhaven-wildlife.ts`](greyhaven-wildlife.ts) imports each pinned payload from canonical storage (offline, hash-verified), runs [`kits/recipes/wildlife.py`](recipes/wildlife.py) once per animal through `external.blender.script@1` with the farm-animals recipe as its declared Python input `farm` (the authored animals take no source input; the baked beasts and the doe also take `sculpts`, `bake` and `monsters`; the boar, bear, badger, lynx and ram run [`wildlife_beasts.py`](recipes/wildlife_beasts.py)), checks each GLB with `scene.import.gltf@2` and exports a `gltf-resources-v1` bundle. It writes `greyhaven.wildlife.tar`, `export.ref.json`, `greyhaven.wildlife.descriptor.json` and `lineage.json`. A rebuild repeats every model byte for byte, the nine baked ones but for a few texels; it takes about ten minutes, most of it the bakes.

`wildlife.prepare(animal, source_path)` also runs in a live Blender after `wildlife.use_farm(<farm_animals module dict>)` (`source_path` is `None` for the authored animals). The tables in the recipe (`ANIMALS`, `SOURCE_CLIPS`, `LAYERED`, `CONTACT_FRAMES`, `BIRD_SPECS`, `BIRD_MOTION`, `ADDER_SLITHER`, `CHARGES`, `CRAYFISH_LEGS`, `CRAYFISH_CLAWS`, `BAT_WING`, `BAT_FOLDED`, `BAT_MEMBRANE`, `ORGANIC`, `CLIP_FRAMES`) hold the heights, the source clips kept, the layered clips' sources and time warps, the attacks' contact frames, the birds' proportions and colours, the adder's slither, the stag's charge, the toad's hop and the bat's dive, the crayfish's legs and claws, the bat's wing, its folded wing and its membrane's helper bones, the detail textures and the clip lengths.

## Descriptor `greyhaven-wildlife-descriptor-v1`

Attached as `wildlife-descriptor` to `greyhaven.wild.stag/default` and written beside the tar. It has the farm descriptor's shape: the conventions, the clip names (`names`, the `required` `Idle`, `Walk` and `Eat`, the `birds`' extra `Fly`, the `hostile` creatures' combat clips, the lynx's, adder's and bat's own `species` sets and which are `oneShot`), and per animal its key, whether it is a `bird`, `hostile` and carries the combat clips (`combat`, #782), `idleBounds`, `size`, `triangles`, `joints`, per clip its `seconds`, `loop`, source clip name (`authored` for the original animals, `<clip>+layer` for a layered one, `<clip>+<clip>+layer` for one blended from several) and, on attacks, `contactSeconds`, on travelling clips `travelSpeed` or `rootTravel`, then `walkTravel`, the `restClip` and `moveClip` (`Idle` and `Walk` but for the adder and the bat), the adder's `length`, the bat's `flight` (#784), a `collisionProxy` (a box around the rest pose, glTF axes: `center` and `size`) and provenance.

## Release

The finished models are committed in `web/public/kits/greyhaven.wildlife`.

`test/blender/greyhaven-wildlife/` builds the real bundle and checks the keys, one skin with every mesh skinned and the expected clips per animal, one-shot attacks that land inside their clip, a death of at least a second, grounded and centred bounds, the +Z facing, the heights (the adder's length), the collision boxes, the lynx's and adder's root motion, the stag's and ram's charges, the toad's hop and the `combat` flag, the bat's centre origin, `flight` and dive, in-place walks, the triangle counts, provenance and a replay that is byte-identical but for a few baked texels of the twelve baked animals, on those twelve the triangle budget, the maps and the levels, and on the five of the shared quadruped the joints mmorpg measures. It skips without Blender or with unhydrated sources.

