# Greyhaven ambient animals

The kit `greyhaven-ambient-animals` supplies a cat, a dog and a small rodent for Greyhaven's non-interactive ambience ([#364](https://github.com/moritzbrantner/asset-tooling/issues/364), consumer [mmorpg#419](https://github.com/moritzbrantner/mmorpg/issues/419)). Each animal is an existing CC0 Quaternius model with its own authored `Idle` and `Walk` clips; nothing is modelled or animated from scratch, though the cat is refined (below). The game owns placement, wandering, collision and everything else about behaviour.

| Key (variant `default`) | Source (CC0-1.0) | Catalog source | Size in metres (W × H × D, idle) | Triangles | Joints | Idle / Walk (s) |
| --- | --- | --- | --- | --- | --- | --- |
| `greyhaven.ambient.cat` | Quaternius *Animal Pack Vol.2*, `Blends/Cat.blend` ([OpenGameArt](https://opengameart.org/content/animated-animales-low-poly)) | `quaternius.animal-pack-vol2.cat-blend` | 0.14 × 0.45 × 0.56 | 3,894 | 24 | 1.67 / 1.33 |
| `greyhaven.ambient.dog` | Quaternius *Ultimate Animated Animals*, `ShibaInu.glb` ([pack](https://quaternius.com/packs/ultimateanimatedanimals.html)) | `quaternius.ultimate-animated-animals-shibainu-glb` | 0.23 × 0.65 × 0.89 | 1,950 | 46 | 3.33 / 1.04 |
| `greyhaven.ambient.rodent` | Quaternius *Easy Enemy*, `Rat.glb` ([pack](https://quaternius.com/packs/easyenemy.html)), re-tinted brown | `quaternius.easy-enemy-rat-glb` | 0.11 × 0.17 × 0.50 | 4,004 | 31 | 2.38 / 1.33 |

The numbers are from the build of 2026-10-24 (the cat's from 2026-11-17); the descriptor carries each build's measurements. The packed tar is about 1.05 MB, two shared detail textures included (#780).

- **The cat's refinement** ([mmorpg#799](https://github.com/moritzbrantner/mmorpg/issues/799)). The source cat is 400 flat-shaded faces and looked crude at the game camera. The recipe shortens its snout, subdivides it once (Catmull-Clark, weights carried) and smooth-shades it, triangulates on a fixed diagonal, and adds amber eyes with slit pupils skinned to the head (one new `Eye` material; the pupils reuse the fur). Its source walk eased every paw in and out of each stance, so no body speed kept a paw still. The recipe straightens each stance into one linear, flat backward sweep of the same length for all four paws and retimes the cycle from 40 to 32 frames. A planted paw then moves back at one constant speed, and the descriptor records it as `walkStride`: 0.347 m per 1.333 s cycle, so 0.260 m/s. `walkSlip` is the largest deviation from that speed per frame, measured at 0.

- **Organic surface ([#780](https://github.com/moritzbrantner/asset-tooling/issues/780)).** The dog and rodent used to read as faceted metal: their sources author metallic 0.4 and roughness 0.415, which the recipe passed through, and their meshes were flat-shaded, every triangle its own three vertices. Every material is now one nonmetallic Principled BSDF with roughness 0.25 (eyes) to 0.9 (coats) (`ORGANIC`). Coats multiply their colour by a generated short-hair detail texture and the noses, ears, paws and tails by a soft skin one (128 × 128 PNG, glTF `baseColorTexture` times `baseColorFactor`, box-projected UVs in metres), the approach of the farm animals ([#781](https://github.com/moritzbrantner/asset-tooling/issues/781)) and wildlife ([#779](https://github.com/moritzbrantner/asset-tooling/issues/779)); the two textures are identical across animals, so the bundle carries each once. The dog and rodent are welded and shade smooth below 75° creases, which also drops about half their vertices. The cat's near-black fur is lifted to charcoal (0.13), still dark, so its hair shows. Geometry, rigs, clips and stride are unchanged. Before/after renders at the game camera are in [`review/greyhaven-ambient-animals-780/`](https://github.com/moritzbrantner/asset-tooling/blob/d7db4f9/review/greyhaven-ambient-animals-780/).
- **Why these sources.** The dog comes from the same pack as mmorpg's adopted Wolf, so it shares its rig layout and clip names. The cat is the only CC0 animated Quaternius cat; its pack shades with Diffuse BSDF nodes, which the recipe carries to Principled materials so the glTF keeps its dark fur and white paws. The rodent is the Easy Enemy rat that mmorpg already vendors, made smaller and brown so it does not read as the hostile grey Rat.
- **Not the #128 proof.** This adopts the plain skinned-glTF clip convention mmorpg already loads for its Wolf, Rat and Pig. It adds no non-humanoid profile, rig validation or species catalog, and does not preempt [#128](https://github.com/moritzbrantner/asset-tooling/issues/128)'s Zoo-first proof.

## Conventions

- Metres, +Y up, right-handed. The head faces **+Z**. The origin is the centre of the idle footprint on the ground (y = 0).
- One root node per GLB, named by the key. It carries the uniform scale and turn; the source armature, skinned mesh and materials are otherwise unchanged.
- Exactly two looping, **in-place** clips, `Idle` and `Walk` (the walk's measured travel is below 1 mm). A consumer moves the root itself and may speed up the walk to match its pace; the cat records the pace at which its paws plant (`walkStride` per Walk cycle).
- Sizes: the dog stands 0.65 m and the cat 0.45 m at the top of their idle poses (tail included). The rodent is 0.5 m from nose to tail tip, a little larger than life so it stays visible at Greyhaven's default 12 m orbit distance.

## Build

```sh
git lfs pull --include="assets/canonical/quaternius.animal-pack-vol2.cat-blend/**,assets/canonical/quaternius.ultimate-animated-animals-shibainu-glb/**,assets/canonical/quaternius.easy-enemy-rat-glb/**"
ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-ambient-animals.ts
```

[`kits/greyhaven-ambient-animals.ts`](greyhaven-ambient-animals.ts) imports each pinned payload from canonical storage (offline, hash-verified), runs [`kits/recipes/ambient_animals.py`](recipes/ambient_animals.py) once per animal through `external.blender.script@1`, checks each GLB with `scene.import.gltf@2` and exports a `gltf-resources-v1` bundle. It writes `greyhaven.ambient-animals.tar` (+ `.sha256`), `export.ref.json`, `greyhaven.ambient-animals.descriptor.json` and `lineage.json`. A rebuild packs the same tar bytes; it takes about ten seconds. Snap Blender needs `TMPDIR` under `$HOME`.

`ambient_animals.prepare(animal, source_path)` also runs in a live Blender, which is how the sizes were reviewed at the game camera (12 m, 0.42 rad pitch, 50° field of view).

## Descriptor `greyhaven-ambient-animals-descriptor-v1`

Attached as `ambient-animals-descriptor` to `greyhaven.ambient.cat/default` and written beside the tar. It holds the conventions above, the clip names, and per animal its key, `idleBounds`, `size`, `triangles`, `joints`, clip durations with their source clip names, `walkTravel`, for the cat `walkStride` (metres per Walk cycle) and `walkSlip` (metres per frame), and provenance: pack, member, catalog source, licence, the source `AssetRef` and the recipe hash.

## Release

The finished models are committed in `web/public/kits/greyhaven.ambient-animals`.

`test/blender/kits/greyhaven-ambient-animals.test.ts` builds the real bundle and checks the keys, one skin and exactly `Idle`/`Walk` per animal, grounded and centred bounds, the +Z facing, the sizes, in-place walks, nonmetallic materials and textured fur, the cat's dark fur, eyes, triangle range, 32-frame walk and planted stride, the rodent's brown fur, provenance and a byte-identical replay. It skips without Blender or with unhydrated sources; the hosted `blender-script` job hydrates the three sources and runs it.
