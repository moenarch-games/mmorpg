# Greyhaven waterside masonry

A modular dry-stone kit for a narrow brook through Greyhaven's Outpost ([#915](https://github.com/moritzbrantner/asset-tooling/issues/915), for [mmorpg#1598](https://github.com/moenarch-games/mmorpg/issues/1598)), built to the [kit standard](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md). It follows the owner's reference, [`greyhaven-masonry/brook-style.png`](https://github.com/moritzbrantner/asset-tooling/blob/23bfcfd4/docs/greyhaven-masonry/brook-style.png): a narrow channel between battered dry-stone retaining walls with flat coping to walk on, steps down to the water, timber-framed houses on stone plinths close to the water, a footbridge on stone abutments, and riffles and small cascades over boulders. The owner asked for everything "a bit narrower" (mmorpg#1598, 2026-12-05), so the kit is laid out for a 3 m channel.

It is a reproducible Blender recipe, [`kits/recipes/greyhaven_masonry.py`](recipes/greyhaven_masonry.py). It is original procedural work with no third-party sources. The kit carries no gameplay, and no game places it yet: placing it in Greyhaven is mmorpg#1598's candidate 3.

## Build

```sh
ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-masonry.ts
```

[`kits/greyhaven-masonry.ts`](greyhaven-masonry.ts) runs the recipe once per piece and level (`ASSET_TOOLING_JOBS` at a time, default 3), adds tangents, and encodes the shared atlas to KTX2. It needs KTX-Software's `ktx` CLI, but no network, GPU or LFS payloads.

## Frames and grid

Metres, +Y up, right-handed. Each key is `greyhaven-masonry.kit.<piece>`.

- **Walls, caps, steps and abutments:** the origin is on the walkable top (`y = 0`, the bank's ground) at the middle of the water face line, and the water is towards +Z. A wall's face leans back 0.05 m per metre of height, and its foot runs 0.3 m (`bury`) below the bed. The coping is 0.6 m deep, overhangs the face by 5 cm and is flat to within 6 mm.
- **Foundations and plinths:** the origin is on the house's ground line, with the house's outer wall face on it (at the footprint's edges for a whole foundation). Their faces stand 8 cm proud of the house's walls and go 2 m down, plus the 0.3 m footing.
- **Bed stones:** on the bed at `y = 0`.
- **Grid:** lengths are on a 0.5 m grid and heights on a 0.25 m grid (a riser is 0.25 m). Only the curves' chords are off the grid: two 45° curves make a 90° bend whose ends are on it.
- **Snap and attach nodes** are empty nodes in each GLB and are listed under `sockets` in the descriptor, with their position and yaw about +Y. A `socket.snap.*` node sits on a piece's open end at the top of its face line, turned to the face's normal. Two pieces join where their snap nodes meet with the same yaw. A `socket.attach.*` node marks where something else goes:
  - `socket.attach.landing` on a flight takes the landing's origin.
  - `socket.attach.bridge` on an abutment is the centre of its face line. The settlement props' [footbridge](settlement-props.md) runs along its Z axis.
  - `socket.attach.house` on a foundation takes an Outpost house composition's origin ([Outpost kit](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/outpost-kit.md)).

## Pieces

`h10`, `h15` and `h20` are 1.0, 1.5 and 2.0 m from the coping's top down to the bed.

| Piece | Footprint × height (m) | Triangles (LOD0 / lod1 / lod2) | Collision |
| --- | --- | --- | --- |
| `wall-2m-h10` | 2 × 0.7 × 1.3 | 272 / 96 / 28 | 1 box |
| `wall-1m-h10` | 1 × 0.7 × 1.3 | 146 / 46 / 22 | 1 box |
| `curve-outer-h10` | 5.1 × 1.1 × 1.3 | 586 / 196 / 68 | `collisionMesh` (68) |
| `curve-inner-h10` | 2.3 × 0.9 × 1.3 | 512 / 152 / 56 | `collisionMesh` (68) |
| `corner-outer-h10` | 1.1 × 1.1 × 1.3 | 344 / 120 / 40 | 2 boxes |
| `corner-inner-h10` | 1.6 × 1.6 × 1.3 | 302 / 96 / 40 | 2 boxes |
| `wall-2m-h15` | 2 × 0.7 × 1.8 | 350 / 124 / 34 | 1 box |
| `wall-1m-h15` | 1 × 0.7 × 1.8 | 188 / 58 / 26 | 1 box |
| `curve-outer-h15` | 5.1 × 1.1 × 1.8 | 754 / 252 / 84 | `collisionMesh` (68) |
| `curve-inner-h15` | 2.4 × 0.9 × 1.8 | 694 / 216 / 72 | `collisionMesh` (68) |
| `corner-outer-h15` | 1.1 × 1.1 × 1.8 | 442 / 152 / 48 | 2 boxes |
| `corner-inner-h15` | 1.6 × 1.6 × 1.8 | 386 / 120 / 48 | 2 boxes |
| `wall-2m-h20` | 2 × 0.7 × 2.3 | 454 / 152 / 40 | 1 box |
| `wall-1m-h20` | 1 × 0.7 × 2.3 | 244 / 70 / 30 | 1 box |
| `curve-outer-h20` | 5.1 × 1.2 × 2.3 | 992 / 316 / 100 | `collisionMesh` (68) |
| `curve-inner-h20` | 2.4 × 0.9 × 2.3 | 904 / 264 / 88 | `collisionMesh` (68) |
| `corner-outer-h20` | 1.1 × 1.1 × 2.3 | 582 / 192 / 56 | 2 boxes |
| `corner-inner-h20` | 1.6 × 1.6 × 2.3 | 498 / 144 / 56 | 2 boxes |
| `cap-2m` | 2 × 0.7 × 0.2 | 44 / 10 | 1 box |
| `cap-1m` | 1 × 0.7 × 0.2 | 30 / 10 | 1 box |
| `steps-h10` | 2 × 1.4 × 1.3 | 370 / 154 / 58 | 6 boxes |
| `steps-h15` | 2 × 2 × 1.8 | 628 / 246 / 94 | 8 boxes |
| `steps-h20` | 2 × 2.7 × 2.3 | 932 / 358 / 138 | 10 boxes |
| `landing` | 2 × 0.9 × 0.6 | 44 / 10 | 1 box |
| `abutment-h10` | 3 × 2.5 × 1.3 | 568 / 192 / 52 | 2 boxes |
| `abutment-h15` | 3 × 2.6 × 1.8 | 660 / 224 / 52 | 2 boxes |
| `abutment-h20` | 3.1 × 2.6 × 2.3 | 790 / 272 / 62 | 2 boxes |
| `foundation-8x6` | 8.2 × 6.2 × 2.3 | 3364 / 1286 / 286 | 1 box |
| `foundation-6x7` | 6.2 × 7.2 × 2.3 | 3114 / 1186 / 262 | 1 box |
| `foundation-8x7` | 8.2 × 7.2 × 2.3 | 3522 / 1334 / 298 | 1 box |
| `plinth-2m` | 2 × 0.7 × 2.3 | 192 / 70 / 26 | 1 box |
| `plinth-1m` | 1 × 0.7 × 2.3 | 92 / 34 | 1 box |
| `plinth-corner` | 1.1 × 1.1 × 2.3 | 306 / 136 / 36 | 2 boxes |
| `boulder-1` | 0.8 × 0.9 × 0.6 | 1280 / 320 / 80 | `collisionMesh` (54) |
| `boulder-2` | 0.7 × 0.6 × 0.5 | 1280 / 320 / 80 | `collisionMesh` (62) |
| `boulder-3` | 0.6 × 0.5 × 0.4 | 1280 / 320 / 80 | `collisionMesh` (66) |
| `riffle-2m` | 2.2 × 1.3 × 0.3 | 800 / 200 / 100 | none |
| `riffle-3m` | 3 × 1.1 × 0.4 | 1200 / 300 / 140 | none |
| `cascade-2m` | 2.2 × 1 × 0.7 | 1440 / 360 / 80 | 1 box |
| `cascade-3m` | 3.1 × 1.1 × 0.7 | 2160 / 540 / 120 | 1 box |

- **Channel walls** are dry stone: uneven courses of rounded stones, small chinking stones in the gaps, dark voids and moss in the joints. Their faces carry the stones' relief in the geometry at the first two levels, and it fades out over the last 15 cm of each end, so neighbours meet flush. The faces darken and turn green over the 0.6 m above the bed (COLOR_0). Their backs, which stand against the bank, are closed with plain faces, so a piece reads solid from any side.
- **Curves:** `curve-outer` is concave (the outer bank of a bend, face radius 6 m), and `curve-inner` is convex (the inner bank, face radius 3 m). They are concentric, so a bend keeps the 3 m channel. Their stones run two texture repeats, so the pattern continues into straight walls.
- **Corners** have 1 m legs. `corner-outer` is convex, with dressed quoins in alternating courses. `corner-inner` is concave, and its two faces lean back and meet on a line.
- **Steps** are a 2 m module in place of a wall. A 1.2 m flight in 0.25 m risers and 0.32 m treads comes down towards the water between two cheek walls with coping. The last tread ends on the face line one riser above the bed, where `landing` (three slabs, 2 × 0.9 m) or the bed goes. The flight is set into the bank, so the game's terrain has to cut the bank away over `module.cut`. It keeps the channel narrow.
- **Abutments** are coursed piers, 3 m wide (the 2.2 m footbridge with 0.4 m to spare each side) and 0.4 m proud of the wall line, with a kerb and a paved seat flush with the bank that reaches 2.1 m back. Walls snap to their sides. The footbridge's 6.6 m level deck ends on the seats for a channel between 3.0 and 6.6 m wide. Its ramps then come down onto the bank behind.
- **Foundations** fit the Outpost house (8 × 6 m), smithy (6 × 7 m) and farmhouse (8 × 7 m) footprints: coursed faces with quoins and a 12 cm plinth course round the top. The game sinks them into the lower bank, so the drop shows where the bank falls away to the water. `plinth-2m`, `plinth-1m` and `plinth-corner` build the same thing round any other footprint on the 1 m grid: a corner's 1 m legs plus 2 m and 1 m modules.
- **Bed stones:** `boulder-1..3` are single mossy boulders with a convex `collisionMesh`. `riffle-2m` and `riffle-3m` are low stones across the channel that break the water's surface. They are walked through and declare `collision: "none"`. `cascade-2m` and `cascade-3m` are a sill of big flat-topped stones across the channel along X, its crest on `y = 0`. The bed upstream (−Z) lies 0.1 m below the crest, and downstream (+Z) 0.35 m below it, with smaller stones at the foot. A sill is a walkable solid. Stones read wet below the waterline (COLOR_0).

**Collision:** box `collisionProxies` (tag `solid`, the top at the walkable surface) on walls, corners, caps, steps (one box per tread, the threshold and both cheeks), the landing, abutments (pier and seat), foundations, plinths and cascades. Curves carry a closed `collisionMesh` of their annular sector, and boulders a convex one. Each is at most 240 triangles.

**Levels:** level 1 drops the stones' chamfers and halves the faces' grid, and level 2 flattens the faces, merges the coping into strips and drops the quoins. Levels end at 60 m and 180 m at the descriptor's 60° reference field of view for a piece up to 1 m across, and further out for larger pieces, in proportion to the widest side (`scaledLodDistances`, up to four times). The coping alone (`cap-*`), the landing and `plinth-1m` have two levels. The descriptor (the `greyhaven-masonry-descriptor` attachment on the first piece) has `lodSelection` and per-piece `lods`, in the format of the [nature bundle](https://github.com/moenarch-games/kit-nature/blob/main/kits/greyhaven-nature.md#levels-of-detail).

**Materials and textures:** one opaque material, `greyhaven-masonry`, on a 2048 px KTX2 atlas (colour, normal and roughness), times the vertex tint (COLOR_0). The atlas holds a 2 × 2.5 m dry-stone face, a 2 × 2.5 m coursed face, and 1 m cells of plain stone, a dressed top, water-worn stone and lichen-covered stone. The colours are Greyhaven's rock and moss palette (`PALETTE` in `cliff_outcrop.py`). The kit costs 1 material, 1 draw call per piece, 12 MB of texture memory and a 5.1 MB download (`greyhaven-masonry.kit.tar`, 5.6 MB). The full-detail triangle counts keep to the kit standard's guides: modular pieces up to about 1,000, bed stones up to 2,160 and the whole-house foundations up to 3,522.

## High to low

`wall-2m-h15` is built high to low (#1038, the [kit standard's rule](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md#high-to-low)) through the [high-to-low module](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/high-to-low.md#the-module)'s registered operations, as `MASONRY_HIGH_TO_LOW` in the build script declares. The kit's other pieces follow in #1029's slice 4.

1. **Source.** The recipe's level `"source"`: full detail on a 2 cm face grid (`SOURCE_STEP`), so the atlas's relief displaces every joint; then `mesh.high-to-low.source@1` with the `stone` class (seed 915, amplitude 8 mm, edges split to 1.2 cm): worn arrises on the coping, chips out of its edges, hairline fractures and tool marks, about 130,000 triangles.
2. **Game mesh.** `mesh.high-to-low.simplify@1` collapses the source to the recipe's own LOD0 count (350 triangles), keeping the atlas's UV seams, the damp tint and the snap nodes.
3. **Bake.** `mesh.high-to-low.bake@1` unwraps the game mesh onto `TEXCOORD_1` and bakes the source's object-space normal (the atlas's own normal map included, which the source wears) and occlusion there, at `highToLowMapEdge`'s size for its area (512 px, about 0.7 cm per texel). The atlas stays on `TEXCOORD_0`.
4. **Levels.** `lod1` collapses from the baked LOD0 to the recipe's count (124), keeping both UV sets, so it reads the one bake through its mip chain. `lod2` stays the recipe's own (34 triangles on the atlas): no collapse reaches it, since the recipe merges the coping into strips and five closed coping stones alone take 60 triangles (collapsed to 34, a stone vanished and the back opened, 19.9 from full detail at the game camera in render-engine against 6.6), and where it starts the bake would show on a few pixels.

LOD0 and `lod1` draw with `greyhaven-masonry-baked.wall-2m-h15`: the atlas's colour (times COLOR_0) and roughness on `TEXCOORD_0`, the bake's `normalTexture` and `occlusionTexture` at `texCoord` 1, `extras.normalMapSpace: "object"`, no tangents. Its descriptor entry's `highToLow` gives the source, the maps' size and texel, and the levels; the top-level `highToLow` states the rule. It adds a material and two textures (a 512 px UASTC normal map and an occlusion map). No game places the kit yet, so the piece changes in place.

`ASSET_TOOLING_HIGH_TO_LOW_REVIEW=<dir>` writes its triptych twice: the high-to-low LOD0, and the recipe's own LOD0 as it shipped before (its tangent-space atlas normal), both against the source.

## Review

[`greyhaven_masonry_review.py`](https://github.com/moritzbrantner/asset-tooling/blob/23bfcfd4/adapters/blender/greyhaven_masonry_review.py) renders each piece from three angles, and a brook laid out like the reference. The brook has 1.5 m walls on both banks, a flight with its landing, the footbridge on two abutments, a riffle, a cascade and boulders, fences, and the Outpost house on `foundation-8x6`. It is rendered from the reference's angle, from the Greyhaven game camera (12 m, 0.42 rad pitch, 50° field of view) and from above. The house and footbridge need `assets/authored/outpost-kit.blend` (Git LFS).

```sh
blender -b --factory-startup --python kits/recipes/greyhaven_masonry_review.py -- pieces <out> [piece ...]
blender -b --factory-startup --python kits/recipes/greyhaven_masonry_review.py -- brook <out>
```

## Edit

The tables at the top of the recipe set the dimensions (`HEIGHTS`, `WALL_T`, `BATTER`, `CAP_H`, the curve radii, the stair, pier and foundation sizes), the face grids per level (`FACE_STEP`), the atlas layout (`CELLS`), the masonry patterns (`MASONRY`: course heights, stone proportions, joints, rounding and moss) and the colours and tints. Each piece is a short function in the recipe. To see a change, run the recipe in a live Blender in its own scene:

```python
import bpy, runpy
kit = runpy.run_path("kits/recipes/greyhaven_masonry.py")
kit["use_common"](runpy.run_path("../asset-tooling/adapters/blender/kit_common.py"))
kit["build"]("wall-2m-h15", bpy.context.scene.collection, level=0)
```

## For mmorpg#1598

Candidate 3 places the kit. It will need to:
- cut the banks for the flights over `module.cut`;
- lower the bank beside houses that stand on foundations;
- run the brook's water over the bed between the walls, dropping 0.35 m at each cascade;
- load the kit's colliders from the descriptor's proxies and meshes.
