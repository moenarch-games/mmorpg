# The workings of Greyhaven

Everything in Greyhaven that moves, breaks, hurts or is raised by magic, and the camps, quarry and towers round it: 106 pieces in one kit, [`web/public/kits/greyhaven-workings.kit`](../web/public/kits/greyhaven-workings.kit). Style: Greyhaven's humanlike world, beside asset-tooling's settlement props, Redbrand kit, Outpost kit and Greyhaven masonry.

The game sets the still pieces down in `content/greyhaven/dressing/workings.json`, which [`export-workings-dressing.rs`](../crates/mmorpg-presentation/examples/export-workings-dressing.rs) writes, and moves the others from [`units/workings.rs`](../crates/mmorpg-presentation/src/units/workings.rs).

## Pieces

Keys are `greyhaven-workings.kit.<piece>`. Metres, +Y up, a piece's front along +Z. The origin is the middle of the foot on the ground unless the table says otherwise. What the game's simulation knows as a box, a ball or a volume is as large as that shape.

| Pieces | What, and the shape it keeps to |
| --- | --- |
| `plate-frame`, `pressure-plate` | a kerb 1.6 m square and the 1.4 m plate in it, about its middle; the game sinks and lifts it |
| `rock-cradle`, `cradle-leaf`, `fall-rock-a` to `-c` | the frame falling rocks wait in under a roof (origin: where their undersides rest), its doors (origin: the hinge, reaching along +X), balls of 0.25 m |
| `blade-mount`, `swing-blade` | the beam and the whole pendulum about its pivot; its four blades fill a head 1.4 m along the hinge, 0.4 m across the swing and 1.2 m high, 2.8 m down |
| `spike-pit` | stakes 0.41 m high in a pit 3 × 2 m |
| `crate`, `heavy-crate`, `barrel`, `powder-barrel`, `fence`, each with `-cracked` | whole and struck, about their middles: 0.7 m cubes, barrels 0.6 × 0.9 m, a fence 2.2 × 1 m |
| `crate-lid`, `-end`, `-side`; `barrel-stave`, `-lid`; `fence-post`, `-rail`; the same for the heavy crate and the powder barrel | what they break into, each in the axes of the game's debris table |
| `boulder` | a ball of 0.7 m |
| `target-roundel`, `target-armour` | for a practice dummy, one unit being its height; the roundel's face lies at 0.168 |
| `handcart`, `cart-wheel` | a loaded cart over the ground under it, its wheel about the hub; the descriptor's `hands`, `axle` and `wheel` say how it is held and rolls |
| `mill-hoist` | a braced shaft 2 m square and 8 m high with a deck |
| `windmill-sails` | four sails about their hub, turning about Z |
| `load-crate`, `-sack`, `-firewood`, `-hay`, `-basket`, `-jug` | loads set down |
| `ice-a` to `-d`, each with `-cracked`; `ice-shard-a` to `-c` | uprights 0.6 m wide and up to 3 m high, to stand side by side as a wall, and its splinters |
| `earth-pillar`, `-cracked`, `earth-collar`, `earth-clod-a` to `-c` | a pillar 1.8 m square and 3.6 m high, the ground it broke out of, and what it throws |
| `rail-a` to `-c`, `mine-cart`, `windlass`, `derrick`, `cut-block-a` to `-c`, `spoil-heap` | a quarry: 0.9 m of cart line each, a cart on it, a hand winch over a shaft, a crane 8.5 m high whose boom reaches 6.8 m |
| `tent`, `tent-worn`, `campfire`, `mine-entrance`, `wall-torch` | camps; `flame` says where a fire stands |
| `palisade-a`, `-b`, `gate-post`, `gate-beam` | a stockade in 2.4 m modules and its gate, 5.2 m wide |
| `crop-wheat` | 2.09 m of a field row: a ridge of soil and standing wheat |
| `dock-a`, `-b`, `loading-dock`, `ramp-cart`, `ramp-chute`, `ramp-jetty` | a jetty in 2 m modules, a mill's dock and its ramps |
| `headstone-a` to `-c` | a stone and its mound |
| `tower-wall`, `-wall-slit`, `-band`, `-merlon`, `-deck`, `-door`, `turret-storey`, `turret-roof`, `banner` | a watchtower in 2 m modules: faces, mouldings, battlements, a corner turret 1 m in radius |
| `board-a`, `-b`, `seal-stone` | fill a cube of one either way (`unit` in the descriptor): a game stretches them to half extents of its own |
| `bomb`, `flask`, `smoke-bomb` | thrown |

## Look

[`greyhaven_workings_pieces.py`](recipes/greyhaven_workings_pieces.py) has a function per piece, over the beams, boards, staves, cloth and knocked stones of [`greyhaven_workings_shapes.py`](recipes/greyhaven_workings_shapes.py). [`greyhaven_workings.py`](recipes/greyhaven_workings.py) paints and bakes them: weathered planks, bark, stone and soil from five CC0 Poly Haven scans, with the grain along every board, worn edges, damp and dirt from the ground up. The boxes and lathes are the crypt halls', from asset-tooling.

Faces no eye can reach are taken away before the unwrap (`bare`), so the maps hold about 1 cm a texel on what a player handles and 2 cm on what is large. Five materials: `greyhaven-workings` and `greyhaven-workings.large` on a 2048 px atlas each, `greyhaven-workings.ember` for what shines, `greyhaven-workings.ice` (blended, so what is behind shows through) and `greyhaven-workings.wheat` (cut out).

## Build

[README.md](README.md) says what a build needs. The scans come out of asset-tooling's catalogue; there, once:

```sh
git lfs pull --include="assets/canonical/poly-haven.old-planks-02-diff-*/**,assets/canonical/poly-haven.bark-brown-02-diff-*/**,assets/canonical/poly-haven.rock-boulder-dry-d*/**,assets/canonical/poly-haven.brown-mud-02-diff-*/**"
```

About ten minutes on eight cores, most of it the bake. To look at a few pieces, give the recipe the argument `names`.

## Costs and levels

0.02 to 2 thousand triangles a piece, 15 MB of texture memory, 9.7 MB in the bundle (7 MB gzipped). What stands still in the world has `lod1` and `lod2` (about 40 and 14 %) from 220 triangles up, over the same maps. What moves, breaks or flies has one level: it is seen near.

## Where it departs from asset-tooling's kit standard

- **Five materials, two opaque atlases.** One 2048 px atlas would leave a crate at 2 cm a texel. A frame draws one or two of them.
- **Normals in tangent space**, baked from the shapes' own rounding: pieces are turned, thrown and stretched.
- **Collision** is one box per solid piece. The game collides with its own shapes; what lies inside them declares none.

## Adding a piece

A function with `@piece("name")` in the pieces file. Name what is large in `LARGE`, what stands still in `WORKINGS_PLACED`, and a shape the game knows in `BOXES` of [the test](../web/tests/greyhaven-workings.test.ts).
