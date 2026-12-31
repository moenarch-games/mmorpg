# Sunken shrine and cave kit

This is the build recipe for the MMORPG's Sunken Shrine at the bottom of Stillwater Lake ([#345](https://github.com/moritzbrantner/asset-tooling/issues/345), consumer mmorpg#274 part 2, quest 10 *The Sunken Shrine*). The owner decisions of 2026-10-22 on #345 are:

- **Approach:** authored assets, not code-drawn geometry: a reproducible procedural Blender recipe, [`kits/recipes/shrine.py`](recipes/shrine.py), with a descriptor (collision proxies) and a `gltf-resources-v1` bundle. It uses no imported meshes and no third-party assets; its textures are generated.
- **Palette:** pale weathered limestone/sandstone, teal-green algae on upward faces, ochre silt towards the base, all through Greyhaven's [stone grade](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/stone-grade.md) (#1000), so the algae and silt read as faint olive and warm grey rather than saturated tints.
- **Style:** an ancient lake temple, distinct from the [crypt kit](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/crypt-kit.md): rounded arches, a carved fish-and-wave frieze, fluted drum pillars. The carving is cut geometry on the arch and the altar.
- **Air pocket:** a wider chamber, a proper room module. The MMORPG widens its chamber to fit (a cross-repository follow-up in mmorpg).
- **Details:** hanging weed, silt drifts, fallen blocks, a glowing relic altar (a teal emissive inlay plus a descriptor light hint), shell and barnacle clusters, and a faint light shaft at the cave mouth.

## Build

```sh
ASSET_TOOLING_BLENDER=<blender> bun kits/shrine-kit.ts
```

[`kits/shrine-kit.ts`](shrine-kit.ts) works like the [crypt build](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/crypt-kit.md#build): one `external.blender.script@1` run per module, each GLB imported through `scene.import.gltf@2` with no validator exceptions, the descriptor written from the recipe's observations and the measured bounds, then a `gltf-resources-v1` bundle (`asset.bundle@4`) packed to `<directory>/shrine.kit.tar`, plus `lineage.json` and `export.ref.json`. The masonry (`wall`, `arch`, `pillar`, `pillar-broken`) is the exception: it is laid by [`kits/recipes/shrine_masonry.py`](recipes/shrine_masonry.py) on the [monuments'](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/monuments.md) baked stone, through `bakeRockKitAssets` in [`scripts/baked-rock-kit.ts`](https://github.com/moritzbrantner/asset-tooling/blob/main/scripts/baked-rock-kit.ts) ([The masonry](#the-masonry)). The build takes about ten minutes and needs the hydrated monument scans (`git lfs pull --include="assets/canonical/poly-haven.rock-face-03-diff-2k-jpg/**,assets/canonical/poly-haven.rock-face-03-disp-2k-jpg/**,assets/canonical/poly-haven.mossy-rock-diff-2k-jpg/**"`), but no network or GPU. Snap Blender can only read and write under `$HOME`, so set `TMPDIR` to a directory there.

`shrine.build(part, collection, location)` also runs in a live Blender session once `shrine.use_common(runpy.run_path("kits/recipes/kit_common.py"))` has bound the shared helpers ([`kit_common.py`](https://github.com/moritzbrantner/asset-tooling/blob/main/adapters/blender/kit_common.py), #426), for example through the Blender MCP, to watch the modules or lay out a review scene.

## Modules

The shrine modules sit on a 4 m grid, the MMORPG's terrain grid. The cave modules keep a 4 m wide, 3 m high clear passage along +X, the size of the MMORPG's current cave colliders.

| Key | Category | Triangles | Footprint W × D × H (m) | Collision proxies |
| --- | --- | --- | --- | --- |
| `shrine.kit.air-pocket` | cave | 12,672 | 8.000 × 9.600 × 6.599 | `floor`, `north-wall`, `south-wall`, `roof`, four shoulders |
| `shrine.kit.altar` | prop | 12,576 | 1.800 × 1.300 × 1.042 | `altar` |
| `shrine.kit.arch` | structure | 14,572 | 4.044 × 0.740 × 3.994 | `left-jamb`, `right-jamb`, `crown` |
| `shrine.kit.cave-end` | cave | 7,968 | 5.574 × 5.600 × 5.199 | `floor`, `north-wall`, `south-wall`, `roof`, `end-wall` |
| `shrine.kit.cave-mouth` | cave | 7,880 | 6.600 × 8.604 × 7.800 | `floor`, `north-wall`, `south-wall`, `roof` |
| `shrine.kit.cave-tunnel` | cave | 6,528 | 4.000 × 5.600 × 5.199 | `floor`, `north-wall`, `south-wall`, `roof` |
| `shrine.kit.fallen-blocks` | prop | 772 | 2.245 × 2.218 × 0.799 | `block.0`–`block.2`, `drum` |
| `shrine.kit.floor` | structure | 836 | 3.988 × 3.988 × 0.197 | `floor` |
| `shrine.kit.hanging-weed` | prop | 256 | 0.429 × 0.383 × 1.560 | none |
| `shrine.kit.pillar` | structure | 2,648 | 0.800 × 0.800 × 3.000 | `pillar` |
| `shrine.kit.pillar-broken` | structure | 2,508 | 0.800 × 0.800 × 1.908 | `pillar` |
| `shrine.kit.shells` | prop | 2,032 | 0.909 × 0.810 × 0.393 | none |
| `shrine.kit.silt-drift` | prop | 1,392 | 2.710 × 1.845 × 0.223 | none |
| `shrine.kit.wall` | structure | 704 | 3.988 × 0.618 × 2.994 | `wall.0`–`wall.3`, one per metre |

The numbers are from the build of 2026-10-24; the descriptor carries the measured values of each build.

- **`wall`:** a broken limestone wall, 4 m wide and 0.6 m thick, laid in 0.6 m courses. It stands 3 m at its left (−X) end and falls to about 1.6 m at its right; the stones at the break have lost a corner. Its four proxies follow the broken top.
- **`arch`:** a 4 m module, 4 m high. Its round arch is 2.4 m wide, with the springline at 1.8 m and the crown at 3.0 m. Nine voussoirs and a proud keystone form the arch, springing from moulded imposts (an ovolo under a fillet) on jambs of dressed courses over a projecting plinth course. Above it runs a frieze carved into its front (+Z) face: breaking waves in the lower band and swimming fish in the upper band. A cornice of three stones with a cyma under the corona tops it; the right stone is broken short. The opening's faces stand 12 mm back from the declared opening, so worn stone never reaches into it.
- **`pillar`**, **`pillar-broken`:** fluted drum pillars (20 flutes between fillets, with a slight swelling) on a square plinth and an Attic base, as the monuments' columns. The full pillar has three drums and a Doric capital. The broken one ends in a slanting, jagged break in its second drum.
- **`floor`:** a 4 × 4 m flagstone tile of the sunken plaza, whose top is at y = 0, 0.2 m thick.
- **`altar`:** a dais, a body carved front and back with the fish-and-wave frieze, and a top slab with a raised dish. A teal emissive ring rings the dish and a teal emissive wave runs along the top's front edge. The empty node `relic` marks where the Sunken Relic rests.
- **`cave-tunnel`:** 4 m of rock passage (x −2..2), open at both ends.
- **`cave-mouth`:** a tunnel module whose −X end opens through a rock outcrop onto the plaza. Its rim curls back into the lake bed and its floor apron slopes into the plaza silt. A faint, open-ended light shaft falls onto the plaza in front of it, with an empty node `light-shaft` at its top.
- **`cave-end`:** a tunnel module closed at +X by a rough half dome: the altar chamber.
- **`air-pocket`:** a room 8 m long (x −4..4) and 8 m wide (z −4..4) inside its rock. Its walls are 3.5 m high and its vault 5 m. Over its last 1.5 m at each end it narrows to the tunnel's cross-section, so it joins tunnel modules at x = ±4.
- **Props:** `fallen-blocks` (three tumbled blocks and a fallen fluted drum), `hanging-weed` (ribbon weed whose origin is its anchor at the top, hanging along −Y), `silt-drift` (a low rippled mound) and `shells` (clam shells and barnacles on a stone).

## Look and materials

- **Limestone** (until #1000 the floor, altar and fallen blocks, which now use the [baked props page](#the-stone-props)): a pale, warm limestone with faint sandstone bedding and solution pits (colour, normal and ORM at 1024 px). Blocks are chamfered and some corners are chipped. They stand slightly proud of a dark mortar core.
- **Cave rock:** a darker, coarser rock texture (colour, normal and ORM at 1024 px). The rock surface is displaced by Blender's fixed Perlin noise, sampled on a torus. The noise repeats every 4 m along the cave and closes round the cross-section, so every open end of every cave module has the same cross-section and any sequence of cave modules joins without seams. The texture's U is x / 4 m, so it also runs on across joins.
- **Algae and silt** (the scripted modules): vertex colours (`COLOR_0`, which multiplies the base colour). Teal-green algae grows on upward faces in noise patches. Ochre silt gathers towards the base of every module and on low upward faces.
- **Carving:** the frieze is a 1.5 cm grid displaced by a cut pattern: a raised border and fillet, filled waves with a cut curl, fish with a forked tail, a cut eye and a gill line. The cut ground is darkened so that the carving reads at a distance.
- **Plain colours:** mortar, the inlay, weed, shell, barnacle and the light shaft use plain colours. The inlay uses only `emissiveFactor`, because `scene.import.gltf@2` accepts no extensions. Weed and the light shaft are double-sided. The light shaft is alpha-blended at 6 % opacity.
- **Masonry:** the wall, arch and pillars are the monuments' baked stone on one 2048 px atlas page, material `shrine-stone` ([The masonry](#the-masonry)).
- **Bundle:** nine KTX2 textures in all, each stored once (see [Textures on the GPU](#textures-on-the-gpu)).
- **Determinism:** there is no randomness. Variation comes from SHA-256 of fixed keys and from Blender's fixed noise; the textures come from numpy's legacy `RandomState`.

### Textures on the GPU

Every texture ships as KTX2 (Basis Universal, `KHR_texture_basisu`, required, no PNG or JPEG fallback), with a full mip chain and encoded once per image by the shared kit pass (`ktx2Asset`, [`src/kit-bundle.ts`](https://github.com/moritzbrantner/asset-tooling/blob/main/src/kit-bundle.ts), with KTX-Software's `ktx` CLI): base colour ETC1S sRGB, ORM and other data ETC1S linear, normals UASTC. A GPU transcodes Basis to a block format of at most 1 byte per texel, a quarter of RGBA8. Consumers need a Basis transcoder (in three.js, `KTX2Loader` registered with the `GLTFLoader`); a client without one cannot read the bundle. The six textures are about 1.7 MB; the tar went from 8.2 MB (six PNGs) to 6.4 MB.

## The masonry

[#981](https://github.com/moritzbrantner/asset-tooling/issues/981) relaid the wall, the arch and the two pillars in the [monuments'](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/monuments.md) stone, so the arch and the stump stand beside the monuments in mmorpg's Wolfrun ruins (mmorpg#1693) without looking like another kit.

- **The recipe:** [`shrine_masonry.py`](recipes/shrine_masonry.py) describes the pieces in the monuments' block language. It keeps `shrine.py`'s frame, modules, opening, course layout, wall break and frieze pattern, and its own collision boxes. Then it hands `monuments.py` its piece table, atlas page and node names, and lets it run.
- **What that gives:** the stones are sculpted with worn, chipped joints. The bake adds cavity shading, grain, lichen and soil. Hidden faces go before a seam-aware unwrap, and the far levels are hulls ([Levels of detail](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/monuments.md#levels-of-detail)).
- **Game meshes:** a run of stones is one game block, as with the monuments' walls, so no joint is a slit to see through.
- **Levels:** every piece has `lod1`, `lod2` and `lod3` (40, 18 and 8 % of its triangles). Its descriptor entry carries `lods` (LOD0 to lod2, read by the top-level `lodSelection`) and a measured kit-lod-chain-v1 `lodChain` (#960, read by `lodPolicy`). The other modules have one level.
- **Material:** one, `shrine-stone`, on a 2048 px page (colour, normal and a half-size roughness) holding the four pieces.
- **What changes for a game:**
  - The footprints and collision boxes are those #345 shipped. The arch's opening, module and every proxy name are unchanged.
  - The masonry no longer carries the teal algae and ochre silt vertex colours: its moss and dirt are baked, as on the monuments. That holds at the Sunken Shrine too.
  - The node is now one mesh named `shrine.<part>`.

### The stone props

[#1000](https://github.com/moritzbrantner/asset-tooling/issues/1000) moved the floor, the altar, the fallen blocks, the silt drift and the shells onto the same path, so they fit the art direction's budget of 1,000 triangles for a modular piece and ship #960 chains. `shrine.py` still describes them for a live session, but the kit builds them in `shrine_masonry.py`:

- **floor:** `shrine.py`'s flagstones over a dark mortar bed, sculpted and baked onto one 4 × 4 m game block whose top is y = 0.
- **altar:** the dais, a body of two stones carved front and back with the fish-and-wave frieze, the top slab and the relic dish. The teal inlay ring and wave are laid on the baked game mesh in their own unbaked emissive material, `shrine-inlay-glow`, and LOD0 keeps the empty node `relic`; the descriptor's light hint stays.
- **fallen-blocks:** the three tumbled blocks, chipped, and the fallen fluted drum.
- **silt-drift:** the rippled mound; the lumps are geometry, the ripples are in the normal map.
- **shells:** the shell stone, its barnacles baked into the normal and colour maps, and five ribbed clams round its foot.

Their footprints, collision boxes, relic node and lights are those #345 shipped. Their levels take the policy's top shares (50, 24 and 11.5 % of LOD0, `SHRINE_PROP_LOD_RATIOS`), since a small prop is measured at the 24 px floor, and a chain stops once a level has at most 64 triangles: the floor tile ships LOD0 alone, the silt drift stops at lod1 and the fallen blocks at lod2. The altar's and the fallen blocks' far levels are the masonry's hulls; the floor's, the silt drift's and the shells' are LOD0 collapsed with every loose piece kept (`collapse_islands`), since a hull fuses scattered pieces. The shells stay at most 300 triangles, which the art direction draws without levels, so they keep a plain lod1 and lod2 and no `lodChain`. They share a second 2048 px page and material, `shrine-stone-props`. The limestone textures, mortar, shell and barnacle colours they used go, so the kit still stores nine textures.

## Conventions

- **Units and axes:** metres, +Y up, right-handed. A module's front faces +Z; the cave runs along +X.
- **Origin:** the module's base centre on the floor plane. The floor tile's top is at y = 0 and it extends 0.2 m below. `hanging-weed` is the exception: its origin is the anchor at its top.
- **Joining the cave:** place `cave-mouth`, any number of `cave-tunnel` and `air-pocket` modules, and `cave-end` end to end along +X: tunnel-sized modules at 4 m centres, the air pocket over 8 m. The mouth's −X face meets the plaza.
- **Lights:** the descriptor suggests a teal point light at the relic and a spot light down the light shaft. The GLBs contain no lights.

## Descriptor `shrine-kit-descriptor-v3`

The descriptor is canonical JSON, the `shrine-descriptor` attachment of `shrine.kit.wall`, and [`schemas/shrine-kit-descriptor-v3.schema.json`](https://github.com/moritzbrantner/asset-tooling/blob/main/schemas/shrine-kit-descriptor-v3.schema.json) is its schema. v2 (#981) is v1 plus levels: `lods` on every asset (read by the top-level `lodSelection`; every scripted module has its default alone), and on the wall, arch and pillars a `lodChain` (read by `lodPolicy`) and `lod1` to `lod3` bundle variants. v3 (#1007) is v2 plus shader [surface detail](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/surface-detail.md): the top-level `surfaceDetail` and each asset's own `surfaceDetail`. Every earlier field keeps its meaning; [v1](https://github.com/moritzbrantner/asset-tooling/blob/main/schemas/shrine-kit-descriptor-v1.schema.json) and [v2](https://github.com/moritzbrantner/asset-tooling/blob/main/schemas/shrine-kit-descriptor-v2.schema.json) stay as published.

| Field | Meaning |
| --- | --- |
| `schema`, `units`, `up`, `facing`, `handedness`, `origin` | `"shrine-kit-descriptor-v3"`, `"metre"`, `"+Y"`, `"+Z"`, `"right"`, `"module-base-center"` |
| `grid` | `{ module: 4, wallHeight: 3, wallThickness: 0.6, floorTop: 0, caveWidth: 4, caveHeight: 3 }` |
| `assets[]` | Sorted by `key`. Each has `key`, `role`, `category` (`structure`, `cave` or `prop`), `parentName`, `triangles`, `footprint`, measured `bounds` and `collisionProxies`. |
| `assets[].module` | The wall, the arch, the floor and the cave modules: the module's `width`, `height` and `depth`. |
| `assets[].opening` | The arch: `{ shape: "round-arch", width, springline, crown, depth, min, max }`. |
| `assets[].relic` | The altar: `{ node, position }` of the relic node. |
| `assets[].lights` | The altar and the cave mouth: `{ node, kind, position, direction?, color, suggestedIntensityCandela, suggestedRange }`. |
| `assets[].tunnel` | Cave modules: `{ axis: "+X", length, ends, clear }`. `ends` lists the open ends and `clear` is the passage box that no geometry and no proxy enters. |
| `assets[].airPocket` | The air pocket: the room's clear interior box, where a consumer may author its breathable box. |
| `assets[].anchor` | The hanging weed: `{ at: "top", position, hangs: "-Y" }`. |
| `assets[].lods` | Every asset's levels: the masonry's LOD0 to lod2, every other module's default alone. |
| `assets[].lodChain` | The masonry's kit-lod-chain-v1 chain ([The masonry](#the-masonry)). |
| `lodSelection`, `lodPolicy` | How a consumer reads the `lods` and the masonry's `lodChain`. |
| `surfaceDetail` | Per material the detail normal (`map`, `key`, `tileMetres`, `uvScale`, `strength`, fade) and moss (render-engine's fields, mask `vertexColor.a`): dressed stone and moss on `shrine-stone` and `shrine-stone-props`, rough stone without moss on `shrine-rock` ([surface detail](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/surface-detail.md#kits)). |
| `assets[].surfaceDetail` | The module's own `uvScale` per material. |

The masonry and the stone props carry their moss mask in `COLOR_0`'s alpha on every level; their colour is unchanged.

`collisionProxies` are axis-aligned boxes `{ name, tag, center, size }` in the module's frame. The tags are `solid` and `floor`. The arch's opening and every cave passage stay free, and weed, silt drifts and shells have no proxy because they only render. The MMORPG keeps its own colliders, and it may use, replace or ignore these proxies.

## Release

The finished models are committed in `web/public/kits/shrine.kit`.

## Tests

`kits/test/shrine-kit.test.ts` is its own Blender suite, because the masonry reads the hydrated scans. It checks:

- the tar and the bundle verify, and there are fourteen entries;
- the descriptor conforms to the v2 schema;
- there are exactly nine textures, all KTX2;
- the wall and the arch fill their 4 m module, and the floor's top is y = 0;
- no vertex and no proxy reaches into the arch's round-headed opening;
- no vertex and no proxy of a cave module reaches into its passage, and every open end has the tunnel's cross-section;
- the air pocket is a wider room;
- the masonry keeps the footprints and collision boxes #345 shipped, draws with its one material at every level, and its LOD chains meet the kit LOD policy;
- the kit stays within its cost limit;
- the altar carries the relic node and its light, the mouth its light shaft, and the weed its anchor.

Without `BLENDER_TESTS=1` and `ASSET_TOOLING_BLENDER` it skips.

## Not covered here

- the owner's visual review in the MMORPG's `?scenario=sunken-shrine`;
- the MMORPG side: widening its air-pocket chamber to the room module and mapping its `ids::SHRINE_*` ranges to these models in `mmorpg-scenery`'s `visual_kind` (mmorpg follow-up).
