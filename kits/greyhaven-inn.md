# Greyhaven Outpost inn

This is the build recipe for the first enterable, furnished building of [#272](https://github.com/moritzbrantner/asset-tooling/issues/272), the inn of mmorpg's Greyhaven Outpost (collider 101, consumer [mmorpg#158](https://github.com/moritzbrantner/mmorpg/issues/158)). The issue records the owner decisions: a complete furnished inn, a hinged server-synced `dynamic-door` (mmorpg#158 Q3 = B), and free sources or scripted Blender recipes only (Decisions 1.1.7, 3.1.2 and 6.1.4).

The inn is an original **scripted Blender recipe**, [`kits/recipes/inn.py`](recipes/inn.py), which owns the layout and the colliders. Every part a client draws is a [simple mesh with baked maps](#the-drawn-parts) from [`inn_rooms.py`](recipes/inn_rooms.py) ([#970](https://github.com/moritzbrantner/asset-tooling/issues/970)).

The one third-party source is Poly Haven's CC0 `old_planks_02` photograph (`poly-haven.old-planks-02-diff-2k-jpg` in the catalogue), which all the oak is cut from, the shingles included.

## Build

```sh
ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-inn.ts
```

[`kits/greyhaven-inn.ts`](greyhaven-inn.ts) runs the recipe once per part through `external.blender.script@1`, then imports each GLB through `scene.import.gltf@2`. It measures the descriptor on the imported GLBs, exports a `gltf-resources-v1` bundle (`asset.bundle@4`) and packs `<directory>/greyhaven.inn.tar`. It needs no network and no GPU, but the planks photograph from Git LFS (`git lfs pull --include "assets/canonical/poly-haven.old-planks-02-diff-2k-jpg/**"`). The five bakes take about five minutes on 16 cores. Blender installed as a snap can only read and write under `$HOME`, so set `TMPDIR` to a directory there. The script writes `lineage.json` with the recipe hash and every part's AssetRef.

## Conventions

- **Units and axes:** metres, +Y up, right-handed. The front, which has the door, faces +Z.
- **Origin:** the footprint's base centre. Every part shares this frame, so the parts are placed together with one transform.
- **Footprint:** the roof's eaves span exactly 14 × 10 m, and the ridge is at 6 m. That is mmorpg's inn collider 101 (x 8–22 m, z −5–5 m, 6 m high). The walls stand 0.2 m inside it, at x ±6.8 m and z ±4.8 m, with 0.3 m thickness and 3.2 m height. The room is 13 × 9 m, the ceiling is at 3.0 m and the floor's top is at 0.02 m.

## The drawn parts

They follow the owner's rule of 2026-12-23 (#1324): a triangle is there for the outline, and everything under about 5 cm is in the maps. Each has one material of its own, `greyhaven-inn-<part>`.

`inn_rooms.py` describes each part once and builds it twice:

- **The game mesh** is a quad per plaster panel and per side of a timber, and a few boxes per item.
- **The source** is the same part as a mason and a joiner would make it: laid plinth stones, single floorboards in staggered lengths with their nails, a boarded dado, leaded panes, shutters with ledges and straps, coopered staves and hoops, coursed masonry round the hearth, some 4,000 single shingles. It carries grain and stone relief as bumps.

The source is baked onto the game mesh's unique UVs with `lod_bake.py`: a base colour, an **object-space** normal map (`extras.normalMapSpace: "object"`, no tangents) and one packed map with occlusion, roughness and metallic.

| Part | Colour | Normal and packed maps | Texel | Source triangles |
| --- | --- | --- | --- | ---: |
| `shell` | 2048 px | 1024 px | about 1.2 cm, a pixel of the game camera at 12 m | 123,642 |
| `furniture` | 1024 px | 512 px | about 1 cm; chairs and stools are 1.7 times denser | 24,464 |
| `roof` | 2048 px | 1024 px | about 0.9 cm | 37,604 |
| `ceiling` | 1024 px | 512 px | about 1.4 cm | 20,140 |
| `door` | 512 px | 256 px | about 0.5 cm | 2,324 |

The colour also takes 45 % of the occlusion (`CAVITY`), because a client may read that map alone.

To change the look, edit the tones at the top of `inn_rooms.py`. For the layout, edit `inn.py`: walls, windows, items and colliders come from its tables. In a live Blender, `use(inn.layout(), garden, common)` and `build(part, collection, wood, detail=True)` show the source without a bake.

**Construction outside:** a stone plinth weathered back under an oak sill beam, posts, a head rail over the windows, corner braces and a top plate, with plaster panels 4.8 cm behind the timber face. The windows keep their openings and gain shutters, which stand 6.2 cm out from the wall's collider. **Inside:** a boarded dado, plaster smoked towards the ceiling, posts under the ceiling beams, and floorboards worn pale from the door to the bar.

**Furniture:** twelve chairs, three tables, three stools and four barrels each share one mesh, so an item is a node placed on its model. Only the hearth's mantel and chimney breast stand outside their collider, as they did before.

**Roof:** split oak shingles in 24 courses, greyed and mossed in patches, under a ridge log, between bargeboards that hang 7 cm below the slab and are cut level at the eave. The gables carry the shell's frame on: rafters, a collar, posts and braces over plaster. The slopes' undersides, which only the eaves show, are closed at an eighth of the texel density. The eaves, the gable ends and the ridge are where they were; only the old shingle battens, 2.5 cm proud of the slopes, are gone from the hull mmorpg builds over the roof and ceiling.

**Ceiling:** boards butted over the eight beams, sooty towards the hearth. **Door:** six planks with strap hinges on both faces, ledges and a brace inside, and an iron pull that stands as far out as the ring handles did, so the leaf's box in the descriptor stays.

## Bundle

Every entry has variant `default`. Each is one `scenes/<key>/default.gltf` with its `.bin`.

| Key | Contents | Triangles |
| --- | --- | --- |
| `greyhaven.inn.shell` | Stone-plinth and plaster walls with timber framing, the doorway (1.2 × 2.2 m, centred on the front wall), six glazed windows, the plank floor and the stone threshold. It also has an empty node `door.hinge`. The descriptor is its `inn-descriptor` attachment. | 1,026 |
| `greyhaven.inn.ceiling` | The boarded ceiling and its beams. | 68 |
| `greyhaven.inn.roof` | The gabled shingle roof with the framed plaster gables, the bargeboards and the ridge log. | 218 |
| `greyhaven.inn.door` | The plank door leaf with ledges, iron straps and pulls. The hinge axis is the origin's +Y, the closed leaf runs along +X, and there is an empty node `hinge`. | 68 |
| `greyhaven.inn.furniture` | One named node per item: an L-shaped bar counter (`bar-counter.1`, `.2`), the `back-shelf` with bottles, jugs and tankards, three trestle tables (`table.1`–`.3`), twelve chairs (`chair.<table>.<n>`), three bar stools, four barrels and the `hearth`. | 3,320 drawn, 1,282 stored |
| `greyhaven.inn.collision` | One axis-aligned box per collider, named `collider.<tag>.<name>`. | 408 |

`roof` and `ceiling` are separate entries, so a consumer can hide both for interior views (`hideForInterior`).

## Descriptor `greyhaven-inn-descriptor-v1`

Canonical JSON. Numbers are rounded to 1e-6 m.

| Field | Meaning |
| --- | --- |
| `schema`, `units`, `up`, `facing`, `handedness`, `origin` | `"greyhaven-inn-descriptor-v1"`, `"metre"`, `"+Y"`, `"+Z"`, `"right"`, `"footprint-base-center"` |
| `footprint`, `bounds` | Measured on the shell and roof: 14 × 10 × 6 m, from `[-7, 0, -5]` to `[7, 6, 5]`. |
| `placementFootprint` | The collider-101 footprint the inn is built for. |
| `entries` | The bundle key of each part. |
| `hideForInterior` | `["greyhaven.inn.roof", "greyhaven.inn.ceiling"]` |
| `door` | `key` and `mount` (`parent: greyhaven.inn.shell`, `translation`: the `door.hinge` node, `[-0.6, 0, 4.53]`). `hingeAxis` `[0, 1, 0]`, `closedAngle` 0 and `openAngle` π/2, with `swing: "inward"`: rotating +90° about +Y turns the leaf from +X to −Z, into the room. `leafBounds` is in the door's frame; `closed` and `open` are the leaf's AABBs in the inn frame at those angles. |
| `furniture` | The furniture node names. |
| `colliders[]` | Sorted by node: `{ node, tag, name, frame, min, max }`. `tag` is `wall`, `floor`, `door` or `furniture`. `frame` is `inn`, except the door's leaf collider, which is in the `door` frame and moves with the hinge. |

The colliders are six wall boxes, one floor box, one door box and one box per furniture item (34 in all):

- **Walls:** `front.left`, `front.right` and `front.lintel` keep the doorway open; `back`, `left` and `right` are solid. Windows have no collision gaps, because their sills are 1 m high.
- **Floor:** `interior`, from y = 0 to 0.02 m.
- **Door:** `leaf`, in the door's frame. Turn it with the server's door state through `mount` and the hinge.
- **Furniture:** one box per item, at the item's full extent.

These boxes are inputs for mmorpg's authoritative physics colliders. The game still owns traversability, the door's state and interaction rules (mmorpg#158).

## Release

The models in `web/public/kits/greyhaven.inn` are still the first build of 2026-11. The recipe has been reworked since ([#970](https://github.com/moritzbrantner/asset-tooling/issues/970)): simple meshes with baked maps, under the same keys, footprint and collision boxes. Building the kit replaces the old inn with that one, so look at it in both clients before committing it.

The bundle ships KTX2 textures (`KHR_texture_basisu`), so a consumer needs a transcoder. It reads each part with `readAssetBundleGltf(dir, manifest, "greyhaven.inn.<part>", "default")` and the descriptor with `readAssetBundleAttachment(dir, manifest, "greyhaven.inn.shell", "default", "inn-descriptor")`.

## Tests

`test/blender/kits/greyhaven-inn.test.ts` runs the whole recipe in the hosted `blender-script` job. It checks:

- the bundle and the tar verify, and there are six entries;
- the footprint is exactly 14 × 10 × 6 m;
- every drawn part keeps its triangle budget, its node names, one material and its maps, every item but the hearth stays in its collider, and the door keeps its leaf box;
- the colliders are named by tag, and every furniture item has one;
- no wall collider reaches into the doorway, the closed leaf fits the doorway and the open leaf stays inside the room;
- every furniture box is inside the room, clear of the door's swing and of a 1.2 m path from the door to the bar, and no two items overlap (apart from the two joined counter pieces).

Without `ASSET_TOOLING_BLENDER` it skips.

## Not covered here

These are owned by mmorpg#158: an owner visual review at the gameplay camera, the in-game colliders and the door's server state, and the browser and native consumer checks.
