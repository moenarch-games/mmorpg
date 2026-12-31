# Greyhaven monsters

The kit `greyhaven-monsters` ([#971](https://github.com/moritzbrantner/asset-tooling/issues/971)) supplies the three monsters mmorpg still drew as its own procedural stand-in figures (the provisional-model inventory, [#966](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/provisional-models.md)): the **Mirefin Lurker** (Mirefin Lurker ×4 and Old Tarnjaw), the **Hill Ogre** (Hill Ogre ×3 and the Shrine Warden, which shares its frame) and the Necromancer's **summoned skeleton**. Each is sculpted, painted, baked, rigged and animated by one original recipe, [`kits/recipes/monsters.py`](recipes/monsters.py), with no source model. The game owns placement, movement, collision, hit volumes, combat timing and everything else about behaviour.

| Key (variant `default`) | Size in metres (W × H × D, idle body) | mmorpg content box | Triangles (LOD0) | Joints | Atlas |
| --- | --- | --- | --- | --- | --- |
| `greyhaven.monster.mirefin-lurker` | 0.84 × 1.60 × 1.17 (claws forward, tail back) | 0.7 × 1.6 × 0.7 | 6,064 | 26 | 1024 px |
| `greyhaven.monster.hill-ogre` | 2.27 × 2.80 × 1.29 (arms out, club on the shoulder) | 1.4 × 2.8 × 1.4 | 8,836 | 26 | 2048 px (normal and surface 1024) |
| `greyhaven.monster.skeleton` | 0.66 × 1.60 × 0.59 (sword forward) | 0.5 × 1.6 × 0.5 | 6,256 | 26 | 1024 px (normal, surface and glow 512) |

The heights are mmorpg's content heights: the root node scales each monster to it, measured on the idle body without its weapon. Widths and depths are wider than the content boxes where arms, claws, the tail or the weapon reach out; the descriptor's `collisionProxy` is the idle body's box and `idleBoundsWithWeapon` includes the club or sword.

## What they look like

- **Mirefin Lurker.** A hunched, crouching fish-man: a broad flat head with a jutting underbite of needle teeth, angry brow ridges over bulging amber eyes, catfish barbels, red gill flaps, a tall spined crest from the crown down the spine, finned forearms, long webbed claws and feet, and a short finned tail. Its scaled skin is dark teal on the back with dark perch bars down the flanks, spots and a mottled pale belly, wet and glossy (roughness 0.3 to 0.5). It wears a woven strap with a shell and a ragged loincloth.
- **Hill Ogre.** A 2.8 m brute with short heavy legs, a hanging gut, a hump of shoulder, long massive arms and big fists, and a small head thrust forward under a heavy brow with an underbite and two tusks. Its warty, lumpy olive-grey hide is darker on the back with a paler gut, flushed knuckles, elbows and knees, old pale scars and mud on the feet. It wears a broad leather belt with a bone buckle, a hide kilt front and back, an iron shackle cuff on the left wrist and a leather wrap on the right, and carries a gnarled tree-limb club set with iron studs on its right shoulder.
- **Summoned skeleton.** A human skeleton at a slightly heavy, readable scale (bones 1.6 times life thickness and an enlarged skull, so it holds up at 12 m): every bone a separate rigid piece like a real skeleton's, aged and stained bone with dirt in every crease, cold green lights in the eye sockets (an emissive map), a frayed rag on a rotten belt and a rusted, notched arming sword.

## How they are made

Everything is seeded (`SEEDS`), single-threaded where Blender's own operators are not repeatable, and built twice to the same tar.

1. **Sculpt.** The body is an implicit-surface sculpt over the rig's joints (`*_sculpt`): metaball capsules for limbs, ellipsoids for muscles, gut, hump, brows and jaws, and carving elements for eye sockets and mouths, fused by a voxel remesh (6.5 to 11 mm), then displaced with seeded noise (lumps, warts, skin folds, scales, bone grain). Smaller parts (eyes, teeth, tusks, claws, fins, barbels, straps, cloth, the club's studs, the sword) are modelled meshes wrapped onto the sculpt by ray casts.
2. **Paint.** Each sculpt is painted per vertex with numpy masks (`*_detail`): back and belly gradients, markings, flushes, scars, mud, rust, dirt in creases from a curvature measure, and ambient occlusion from fixed hemisphere ray casts.
3. **Bake.** Cycles bakes each part's sculpt onto its own decimated game mesh in one shared atlas: base colour (painted colour times occlusion), a tangent-space normal map carrying the sculpt and a micro bump of its kind (pores, scales, bark, weave, bone grain), and a metallic-roughness map (and the skeleton's glow). One material per monster.
4. **Rig and weights.** One humanoid skeleton per monster (`*_RIG`): `Hips`, `Spine`, `Chest`, `Neck`, `Head`, `Jaw` and per side `Shoulder`, `UpperArm`, `Forearm`, `Hand`, `Fingers`, `Thigh`, `Shin`, `Foot`, `Toe` (`.L`/`.R`); the Mirefin also `Tail` and `Tail2`; the ogre and the skeleton a `Weapon` joint in the right hand and `WeaponTip` at the striking end. The body is weighted by bone heat, straps and buckles by the nearest body weights, kilts and loincloths from the hips to the thighs, and rigid parts (eyes, teeth, claws, fins, the skeleton's bones, the weapons) fully to one joint. No figure sockets: the club and the sword are part of the monster, so the kit is a `creature` for the Production Studio.
5. **Clips.** Keyed poses over FK rotations, two-bone IK for every leg (feet planted, toe-off and heel-strike pivoting on the toes and heel) and for the weapon arm (the club or blade aimed in the chest's frame or in the world), sampled per frame onto the joints. A one-shot clip whose body would sink below the idle floor is lifted onto it. The skeleton's death settles each loose bone onto the ground, and its `Raise` is that collapse played backwards.

## Clips

24 fps, in place; seconds, contact in brackets. `strike` names the joint that lands the blow and `strikeAtContact` where its tip is then.

| Clip | Mirefin Lurker | Hill Ogre | Skeleton |
| --- | --- | --- | --- |
| `Idle` (loop) | 3.00: crouched, breathing, the gills opening, sudden fish-like head turns, tail sway | 4.00: heavy breathing, looks slowly round, weight shifting, club on the shoulder | 2.00: swaying, a jerk of the skull, teeth chattering |
| `Walk` (loop) | 1.33, 0.63 m/s: crouched lope | 1.50, 0.89 m/s: lumbering stride | 1.17, 0.71 m/s: stiff shamble |
| `Run` (loop) | 0.67, 3.28 m/s: low scramble, jaw open | 1.00, 2.90 m/s: heavy charge | 0.75, 2.71 m/s |
| `Alert` | 1.00: rears up, arms and claws spread wide, hissing with the jaw gaping, trembling | 1.50: crouches, then rears up roaring with the club raised and its left fist up, shaking its head | 1.00: raises the sword, the skull snapping side to side, jaw chattering |
| `Attack_A` | 0.75 [0.333], `Fingers.R`: claw rake, coils right with the claw cocked high, twists through the hips and rakes down across its front, stepping in | 1.75 [0.917], `WeaponTip`: overhead smash, the club swung off the shoulder high behind the head as it rears back and steps in, then the whole body folds forward and down and the club head slams into the ground 1.5 m ahead, holds and is hauled back onto the shoulder | 0.875 [0.458], `WeaponTip`: diagonal slash from over the right shoulder down across to the front left, stepping in |
| `Attack_B` | 1.00 [0.542], `Jaw`: lunging bite, sinks back, springs forward with the jaw gaping and both claws reaching, snaps shut on the catch, worries it | 1.33 [0.625], `Hand.L`: shove, winds back to the left, steps in and drives the flat of its left hand forward, twisting through the hips | 0.917 [0.5], `WeaponTip`: lunging thrust straight ahead, held |
| `Attack_C` | – | 1.25 [0.667], `Foot.R`: stomp, hauls the right knee high roaring and drives the foot down with its whole weight dropping behind it | – |
| `Hit` | 0.33 | 0.42 | 0.33 |
| `hit_flinch_left` / `_right` | 0.583 | 0.667 | 0.542 |
| `hit_stagger` | 0.917 | 1.083 | 0.833 |
| `hit_knockback` | 1.25 | 1.50 | 1.167 |
| `Death` | 1.25: convulses, staggers back a step and falls onto its back, twitching | 2.00: a jolt, staggers back, the knees buckle and it pitches forward onto its face, the club beside it | 1.50: struck apart, the knees give, the bones collapse into a heap, the jaw falls loose and the skull drops last, bounces and rolls |
| `Raise` | – | – | 1.50: the heap assembles itself and stands (the death played backwards), for the summoning |

The hit reactions follow the wildlife beasts' ([#945](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/greyhaven-wildlife.md#hit-reactions-945)), at mmorpg's humanoid lengths (34, 51 and 59 ticks at 60 Hz) scaled per monster: the ogre is heavy and slow, the skeleton light. Each is one-shot, in place and ends on the stance `Idle` starts from. The flinch recoils away from the blow (a blow on the monster's left shoves it to its right): the body leans and turns away, the head whips away and up, the struck arm flies up and the far foot steps out to catch it, peaking at a seventh of the clip. The stagger snaps the head up as it is driven back two steps, slams down onto bent knees, sways shaking its head and steps back to where it stood. The knockback throws it onto its back behind its footprint, holds it down from a quarter to half the clip, then it sits up, gathers its feet and stands by about 70 %.

Measured on the built GLBs (the descriptor's `sinkMetres`): no body sinks more than 1.1 cm below the idle floor in any clip, and the walk's measured travel is below 1 mm.

## Levels of detail

The kit adopts the [kit LOD policy](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/levels-of-detail.md#kit-lod-policy) (#960): every monster ships `default` (LOD0), `lod1`, `lod2` and `lod3` at 50, 25 and 10 % of LOD0's triangles. The levels are index-only over LOD0's own vertices (the [Ranger pilot](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/ranger-lod-pilot.md)'s route for skinned pieces, [`scripts/skinned-lod.ts`](https://github.com/moritzbrantner/asset-tooling/blob/main/scripts/skinned-lod.ts)): meshoptimizer weighs each vertex's skinned position in four sampled clip poses (`MONSTER_LOD_POSES`), its normal and its UV, so a level keeps the skin, the clips and the textures exactly and never tears a bent limb; where the atlas's UV seams stop it short of a far level's share it may collapse across them. Each level is its own GLB with every clip, as the policy asks. Switch distances scale with the monster's widest side from 60, 120 and 180 m; skinned pieces have no impostor. The silhouettes measured at each switch keep an intersection over union of at least 0.98.

## Descriptor `greyhaven-monsters-descriptor-v1`

Attached as `monsters-descriptor` to `greyhaven.monster.mirefin-lurker/default` and written beside the tar: the conventions, the rig, the clip names (`common`, `oneShot`, `reactions`, the contact convention), `lodPolicy`, and per monster its key, what mmorpg fights it as (`mmorpg`: family, templates and content box), `idleBounds`, `idleBoundsWithWeapon`, `size`, `triangles`, `joints` and `jointNames`, per clip its `seconds`, `loop`, `travelSpeed` on the gaits, `contactSeconds`, `strike` and `strikeAtContact` on attacks and `sinkMetres`, then `walkTravel`, `restClip` and `moveClip`, a `collisionProxy` (a box round the idle body, glTF axes), the `lods` and the `lodChain`, and provenance.

## Conventions

- Metres, +Y up, right-handed. The head faces **+Z**. The origin is the centre of the idle footprint on the ground.
- One root node per GLB, named by the key, carrying the uniform scale to the content height. One skinned mesh, one material.
- Every clip stays in place; the gaits' `travelSpeed` says how fast the consumer moves the root.

## Build

```sh
ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-monsters.ts
```

[`kits/greyhaven-monsters.ts`](greyhaven-monsters.ts) runs the recipe once per monster through `external.blender.script@1` (its one input is the shared skinned bake, [`skinned_bake.py`](https://github.com/moritzbrantner/asset-tooling/blob/main/adapters/blender/skinned_bake.py), which paints, unwraps and bakes for every [creature](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md#creatures-and-characters); seven minutes for all three), checks each GLB through `scene.import.gltf@2`, adds MikkTSpace tangents and `COLOR_0`, builds and checks the LOD chain (`checkLodChain`, `checkLodChainDocuments`, silhouettes by [`lod_silhouette.py`](https://github.com/moritzbrantner/asset-tooling/blob/main/adapters/blender/lod_silhouette.py)), encodes the textures as KTX2 and exports a `gltf-resources-v1` bundle. It writes `greyhaven.monsters.tar`, `export.ref.json`, `greyhaven.monsters.descriptor.json` and `lineage.json`.

**Reproducibility is approximate.** A rebuild repeats the geometry, UVs, weights, rig, clips and the descriptor's measurements byte for byte: the atlas is laid out by a fixed projection and shelf packer rather than Smart UV Project and Blender's island packer (both place islands differently run to run), the game meshes are put in a canonical element order (Blender's Triangulate and Data Transfer leave a varying one), the occlusion is ray-cast per vertex rather than by Cycles' AO node, and the bake runs on one thread. The recipe sorts the faces of UV spheres before Simple subdivision. Blender can emit the same sphere with a different face order, which changed the projected normals of the Mirefin's eyes and shell in Blender 5.3 ([#1006](https://github.com/moritzbrantner/asset-tooling/issues/1006)). A handful of rays can still graze an edge, so a few baked texels may come out a few levels apart, changing the KTX2 files and the tar's hash. The recipe spec declares `approximate`, and the kit test compares the baked texels within the tolerance below.

The tables at the top of each section of the recipe hold what to change: the rigs (`OGRE_RIG`, `MIREFIN_RIG`, `SKELETON_RIG`), the sculpts (`ogre_sculpt`, `mirefin_sculpt`, `skeleton_pieces`), the paint (`*_detail`), the parts (`*_parts`), the stances and clips (`*_clips`) and the build settings (`SPECS`). The dev loop is a headless Blender session that `exec`s the recipe and calls `build_model` and `animate`; [`review/greyhaven-monsters/render.py`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-monsters/render.py) renders strips of any clip from a built GLB.

## Release

The finished models are committed in `web/public/kits/greyhaven.monsters`.

`test/blender/greyhaven-monsters/` builds the real bundle twice and checks the keys, the clips on every level, one material with its three maps, the lighting attributes, the grounded and centred idle bounds at the content heights, the collision boxes, in-place walks, loops and one-shots, attacks landing inside their clips in front of the monster, the gaits' speeds, the reactions' lengths, the grounded bodies, the LOD chain and a replay that matches byte for byte but for baked texels at most 8 levels apart in at most one in ten thousand samples.

## What mmorpg changes to use it

This kit changes no consumer (mmorpg #1672, #1692):

- fetch the `greyhaven-monsters` release and draw `greyhaven.monster.mirefin-lurker` for the Mirefin family (Old Tarnjaw at its larger size), `greyhaven.monster.hill-ogre` for the Ogre family (the Shrine Warden too) and `greyhaven.monster.skeleton` for Raise Skeleton minions, in place of the procedural figures in `mmorpg-presentation/src/units/creatures.rs`, with their LOD chains;
- play `Raise` when a skeleton is summoned and `Death` when it crumbles, and the ogre's `Attack_C` for its stomp;
- give the Mirefin and the Ogre wind-up attacks timed by the clips' `contactSeconds` (today `contact_ticks` returns `None` for both families), and measure their reach from `strikeAtContact` rather than the humanoid reference sword;
- measure their hurt tracks per clip from the drawn clips, as for the beasts' reactions, since these are not the Ranger's humanoid tracks.
