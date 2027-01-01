# This game's own models

Models that only this game uses are made here. What several games share comes as numbered releases of `moenarch-games/kit-*`: `<release>.pin.json` among the finished models (`assets/kits`) pins each, `scripts/fetch-kits.sh` fetches them, and Renovate moves the pins. To add one, add its pin, whose `into` is its place under `web/public`, and read it in the clients.

| Kit | What it is | Built by |
| --- | --- | --- |
| [`ability-icons`](ability-icons.md) | the action bar's icons, drawn from SVG files | `ability-icons.ts` |
| [`climbing-kit`](climbing-kit.md) | ladders, a knotted rope and climbing ivy | `climbing-kit.ts` |
| [`discoveries`](discoveries.md) | three finds off the path: a hunter's cache, a lookout, a fen supply cache | `discoveries.ts` |
| [`fortress-kit`](fortress-kit.md) | the Battle Royale fortress: walls, towers, gate, ramps and lifts | `fortress-kit.ts` |
| [`gatherables`](gatherables.md) | what players gather: ore veins, iron ore, boar hides and tusks | `gatherables.ts` |
| [`greyhaven-ambient-animals`](greyhaven-ambient-animals.md) | the cats, dogs and rodents of the villages | `greyhaven-ambient-animals.ts` |
| [`greyhaven-farm-animals`](greyhaven-farm-animals.md) | cows, horses, donkeys, pigs, sheep, goats and chickens | `greyhaven-farm-animals.ts` |
| [`greyhaven-inn`](greyhaven-inn.md) | the inn, with its rooms, furniture, door and roof | `greyhaven-inn.ts` |
| [`greyhaven-marsh-plants`](greyhaven-marsh-plants.md) | reeds, cattails, sedge and water plants for shores and fens | `greyhaven-marsh-plants.ts` |
| [`greyhaven-marshal-house`](greyhaven-marshal-house.md) | the marshal's house, with rooms, furniture, door and roof | `greyhaven-marshal-house.ts` |
| [`greyhaven-masonry`](greyhaven-masonry.md) | dry-stone walls, corners, steps, bridge abutments, small cascades and house foundations along the brook | `greyhaven-masonry.ts` |
| [`greyhaven-monsters`](greyhaven-monsters.md) | the Mirefin Lurker, the Hill Ogre and the raised skeletons | `greyhaven-monsters.ts` |
| [`greyhaven-wildlife`](greyhaven-wildlife.md) | wolves, bears, boars, deer, birds, spiders and the other beasts | `greyhaven-wildlife.ts` |
| [`greyhaven-workings`](greyhaven-workings.md) | traps, breakables, practice targets, the quarry, camps, stockades, watchtowers, wheat, Ice Walls and Earth Pillars | `greyhaven-workings.ts` |
| [`limestone-caves`](limestone-caves.md) | cave mouths, tunnels, rooms, ramps and spikes | `limestone-caves.ts` |
| [`monuments`](monuments.md) | obelisk, columns, statue, memorial wall and mausoleums for graveyards | `monuments.ts` |
| [`settlement-props`](settlement-props.md) | the villages' furniture, fences, crates, wells, carts, mills and tools | `settlement-props.ts` |
| [`shrine-kit`](shrine-kit.md) | the Sunken Shrine and its flooded cave | `shrine-kit.ts` |
| [`spell-effects`](spell-effects.md) | the arrows, knives, vines and ice of the spells | `spell-effects.ts` |
| [spell sprites](spell-sprites.md) | the pictures of the spell effects' particles, in `web/public/effects/spells` | `recipes/spell-sprites.py` |
| [`wolf-den`](wolf-den.md) | the Wolfrun Den's mouth, bedding and bones | `wolf-den.ts` |

The recipes are in `recipes/`. The finished models are committed in `web/public/kits/<name>.kit` (the names the clients know: `shrine.kit`, `settlement.props`, `greyhaven.inn` and so on), where the browser fetches them and the native build embeds them; `assets/kits`, where asset-tooling writes, is a link to that folder. Nobody needs Blender to build or play the game.

`crates/mmorpg-presentation/placed-kits.json` registers a kit for both clients.

## Changing a model

[asset-tooling](https://github.com/moritzbrantner/asset-tooling) is the tool: a checkout beside this repository, with `bun install` done, Blender (`mise run setup:blender` there) and KTX-Software's `ktx`.

```sh
ASSET_TOOLING_BLENDER=<blender> bun kits/<kit>.ts                  # builds, checks the costs, writes the models
ASSET_TOOLING_BLENDER=<blender> bun kits/<kit>.ts --textures half  # a quick look, stays in target/kits
```

Commit the recipe and the models together. Files there are named by their contents, so a changed piece adds only itself. Do not commit pictures of the models. `bun test kits/test/<kit>.test.ts` builds a kit and checks it. Rocks also need `bun scripts/install-coacd.ts` in asset-tooling, and kits with scans its `git lfs pull`, as their guides say. CI does not build kits; `web/tests/<name>.test.ts` checks the finished models.
