# Monuments

Weathered limestone monuments for Greyhaven's graveyards and memorial grounds ([#550](https://github.com/moritzbrantner/asset-tooling/issues/550)), built to the [kit standard](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/kit-standard.md): an obelisk, a broken column and a fallen drum, an urn, a hooded statue, a memorial wall and two mausoleums, one sealed and one you can walk into. It is a reproducible Blender recipe, [`kits/recipes/monuments.py`](recipes/monuments.py). The stone is the [gravestones'](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/gravestones.md): the same CC0 Poly Haven scans, palette and medium weathering. mmorpg places the walk-in mausoleum and builds its Wolfrun ruins from the rest (mmorpg#1693).

[#975](https://github.com/moritzbrantner/asset-tooling/issues/975) rebuilt the stone as it would be laid, so it holds up close:
- **Walls** are dressed stones in level courses, about twice as long as high, with joints that shift from course to course, each stone a touch lighter or darker than the next.
- **Columns** stand on an Attic base (square plinth, torus, scotia, torus). Their shafts are drums with round-bottomed flutes between flat fillets, and a slight swelling. The porch columns carry Doric capitals.
- **Pedestals, plinths and cornices** are turned from real moulding profiles. The mausoleums carry an architrave of two fasciae, a frieze and a projecting cornice under a pediment roof of stone slabs, raking cornices and a ridge stone. The sealed door is two panelled leaves in a moulded frame. The urn has gadroons and handles. The memorial wall has an inscribed tablet.
- **Weathering:** broken corners and the snapped column are cut into the geometry. The bake adds cavity and crevice shading, a fine grain, lichen on exposed faces and soil colour gathering low. The painted moss is lighter than the gravestones', because the game lays the [moss](https://github.com/moenarch-games/kit-nature/blob/main/kits/moss.md) and [ivy](https://github.com/moenarch-games/kit-nature/blob/main/kits/ivy.md) kits over the stone.

## Build

```sh
ASSET_TOOLING_BLENDER=<blender> bun kits/monuments.ts
```

The steps are in [`scripts/baked-rock-kit.ts`](https://github.com/moritzbrantner/asset-tooling/blob/main/scripts/baked-rock-kit.ts). It takes about fifteen minutes on eight cores and needs KTX-Software's `ktx` CLI and the hydrated scans, but no network or GPU. Snap Blender reads and writes only under `$HOME`, so set `TMPDIR` there.

```sh
git lfs pull --include="assets/canonical/poly-haven.rock-face-03-diff-2k-jpg/**,assets/canonical/poly-haven.rock-face-03-disp-2k-jpg/**,assets/canonical/poly-haven.mossy-rock-diff-2k-jpg/**"
```

## Pieces

Metres, +Y up, right-handed, fronts towards +Z, origin on the ground at the centre of the footprint. Each key is `monuments.kit.<piece>`.

| Piece | Footprint × height (m) | Triangles (LOD0 / lod1 / lod2 / lod3) | Collision |
| --- | --- | --- | --- |
| `obelisk` | 1.9 × 1.9 × 4.8 | 615 / 245 / 110 / 48 | base and shaft boxes |
| `broken-column` | 1.5 × 1.5 × 3.8 | 5,028 / 2,011 / 904 / 402 | pedestal and shaft boxes |
| `column-drum` | 0.9 × 0.9 × 0.8 | 1,397 / 557 / 250 / 112 | one box |
| `urn` | 0.8 × 0.8 × 2.1 | 4,017 / 1,605 / 722 / 320 | one box |
| `statue` | 1.1 × 1.1 × 2.9 | 4,375 / 1,750 / 788 / 350 | pedestal and figure boxes |
| `memorial-wall` | 4.3 × 0.8 × 2.2 | 1,503 / 600 / 270 / 118 | one box |
| `mausoleum-sealed` | 5.0 × 6.3 × 4.4 | 6,730 / 2,691 / 1,210 / 538 | floor, body and column boxes |
| `mausoleum-walk-in` | 6.6 × 8.3 × 3.4 | 7,569 / 3,027 / 1,362 / 606 | floor, wall, lintel, sarcophagus and column boxes |
| `mausoleum-walk-in-roof` | 6.0 × 7.2 × 5.0 | 1,144 / 457 / 206 / 92 | none |

- **Levels** in the `lods` end at 60 m and 180 m at the descriptor's 60° reference field of view for a piece up to 1 m across, and further out for larger pieces, in proportion to the widest side (`scaledLodDistances`, up to four times); the `lodChain` adds lod3 ([Levels of detail](#levels-of-detail)). The descriptor is the `monuments-descriptor` attachment on the first piece.
- **Footprints and collision** are as #550 shipped them, to within 3 cm, so placements keep working. The walk-in roof is 13 cm taller, under its new slab roof and ridge.
- **`floor`** boxes on the mausoleums are their walkable steps, 0.28 m high at most.

## The walk-in mausoleum

The room is 4.2 × 5 m and 3.08 m high, entered through a 1.6 × 2.4 m doorway on +Z, with a sarcophagus, a lettered panel on the back wall and pilasters along the side walls.

`mausoleum-walk-in` is the walls, floor and furnishings. `mausoleum-walk-in-roof` is the ceiling, entablature and gable. **They share one frame, so place both with the same transform.** The separate roof exists so a game can hide it while a character is inside and look down into the room. The descriptor's `interior` on `mausoleum-walk-in` names the roof piece and gives the room's `volume` (`center` and `size`) in the piece's frame.

Hiding the roof, moving the camera and lighting the dark room are the game's. mmorpg already does the first for its inn and Marshal's house ([`crates/mmorpg-presentation/src/buildings.rs`](https://github.com/moenarch-games/mmorpg/blob/main/crates/mmorpg-presentation/src/buildings.rs)).

**Materials and textures:** three opaque materials, one per 2048 px KTX2 atlas page (colour, normal and a half-size roughness), each piece on one page only:
- `monument`: the sealed mausoleum, alone.
- `monument-ruin`: the broken column, statue, memorial wall and obelisk.
- `monument-hall`: the walk-in mausoleum and its roof, the urn and the drum.

That is about four times the texels #550 gave each piece, which detail close up needs. The kit costs 3 materials, 1 draw call per piece, 24 MB of GPU texture memory and an 8 MB download (`releases/monuments.json` budget: 3, 25 MB, 9 MB).

## Levels of detail

The kit follows the [kit LOD policy](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/levels-of-detail.md#kit-lod-policy) (#960): every piece has `lod1`, `lod2` and `lod3` at about 40, 18 and 8 % of its triangles, and a measured `lodChain` beside the descriptor's `lods` (which still list LOD0 to lod2 for existing consumers). The chain's levels end at 60, 180 and 400 m, scaled with the piece like the `lods`. The descriptor's top-level `lodPolicy` says how to read it.

- **`lod1`** is LOD0 collapsed, on LOD0's baked maps.
- **`lod2` and `lod3`** are hulls. A collapse can't reduce the masonry, whose game mesh is many open stone faces once the hidden ones are gone. So the recipe (`part: "lod"`) rebuilds the piece's own blocks closed, fuses them with a voxel remesh (`HULL_VOXELS`) and collapses the result. Each vertex takes LOD0's blurred baked colour as `COLOR_0`. The UVs point at a white, flat 16 px swatch (`SWATCH`) in the top-left corner of the piece's page, so a hull draws with the same material.

Every silhouette meets the solid floor of 0.9 at its switch; the lowest is 0.94. A level never changes collision.

- **Baked hulls (#1024).** Every piece's `lod2` and `lod3` also ship as `lod2.baked` and `lod3.baked`: the same hull with its own unique UVs and one material, `monument-baked`, whose maps (128 and 64 px, one 512 px page for the kit) hold the colour, object-space normal and roughness the recipe bakes from the piece's sculpt, as LOD0's are (part `bake`). A consumer that reads object-space normal maps draws them instead of the hulls; the hulls stay for the rest. They carry the moss mask, and the descriptor's `surfaceDetail` lists `monument-baked` with the kit's fields. See [baked levels](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/levels-of-detail.md#baked-levels).

## Surface detail

For render-engine's detail normals and moss (#1007, [surface detail](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/surface-detail.md)) every page names the shared `stone-coursed` detail map (strength 0.7, the ruins' `monument-ruin` 0.85) and Greyhaven moss in the descriptor's top-level `surfaceDetail`, and every piece its own `uvScale` in its entry's `surfaceDetail`, since the pieces' texel densities differ (column drum 8.3, walk-in mausoleum 70.5 repeats per UV unit). Every level carries the moss mask in `COLOR_0`'s alpha (`RUIN_MOSS_MASK`: clumps at edges, corners and the lower quarter of tall pieces, never a sheet; [masks](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/surface-detail.md#masks)); RGB stays white. The fields are additive, so the descriptor stays `monuments-descriptor-v1`.

## Edit

The weathering strengths are the gravestones' (`WEATHER` in [`gravestones.py`](https://github.com/moritzbrantner/asset-tooling/blob/main/adapters/blender/gravestones.py)). Shapes and seeds are in the `PIECES` table and the assembly functions above it: `ashlar`, `drum`, `attic_base`, `doric_capital`, `porch_column`, `entablature` and `pitched_roof`. Moulding profiles are (radius, height) lists, built with `arc` and `entasis`. Tables at the top of the recipe hold:
- the courses and joints: `COURSE`, `STONE`, `JOINT`;
- the per-stone tint: `TINT`;
- the flutes' fillet: `FLUTE`;
- the bake's extra layers: `SURFACE`;
- the painted moss: `MOSS`;
- the game-mesh resolution: `LOW`, `STONE_TRIANGLES`;
- the atlas pages: `PAGES`.

Each block's `moss` scales its moss, which keeps it out of the room and off the statue's arms. A block's `bites` knock chunks off its corners.

How a block's game mesh is made:
- **Walls:** an ashlar wall's stones are sculpt only (`sculpt_only`). Its game mesh is one worn block for the whole wall (`low_only`), so no joint is a slit to see through.
- **Turned and squared stones** are rebuilt at low resolution rather than decimated (`rebuilt`), and unwrap along their own seams.
- **Everything else** is decimated from its sculpt.

Before the unwrap, faces no probe ray can leave are dropped: the joints between stones, the inside of the sealed tomb and anything buried (`drop_hidden`). The bake reaches 3.5 cm out and 9 cm in total (`BAKE_CAGE`, `BAKE_REACH`), so a ray never starts inside an overhanging cap or the next stone.

`kits/test/monuments.test.ts` checks:
- the bundle, collision and the footprints a game places by (`MONUMENT_FOOTPRINTS`, kept as #550 shipped them);
- the LODs and their chains against the policy;
- the cost limit and the room;
- that two builds are byte-identical.

