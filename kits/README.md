# This game's own models

Models that only this game uses are made here. What several games share comes as releases through [`scripts/bundles.json`](../scripts/bundles.json).

| Kit | What it is | Built by |
| --- | --- | --- |
| [`discoveries`](discoveries.md) | three finds off the path: a hunter's cache, a lookout, a fen supply cache | `discoveries.ts` |
| [`greyhaven-marsh-plants`](greyhaven-marsh-plants.md) | reeds, cattails, sedge and water plants for shores and fens | `greyhaven-marsh-plants.ts` |
| [`greyhaven-masonry`](greyhaven-masonry.md) | dry-stone walls, corners, steps, bridge abutments, small cascades and house foundations along the brook | `greyhaven-masonry.ts` |
| [`greyhaven-workings`](greyhaven-workings.md) | traps, breakables, practice targets, the quarry, camps, stockades, watchtowers, wheat, Ice Walls and Earth Pillars | `greyhaven-workings.ts` |
| [`monuments`](monuments.md) | obelisk, columns, statue, memorial wall and mausoleums for graveyards | `monuments.ts` |
| [`shrine-kit`](shrine-kit.md) | the Sunken Shrine and its flooded cave | `shrine-kit.ts` |
| [`wolf-den`](wolf-den.md) | the Wolfrun Den's mouth, bedding and bones | `wolf-den.ts` |

The recipes are in `recipes/`. The finished models are committed in `web/public/kits/<name>.kit` (`shrine.kit` for `shrine-kit`), where the browser fetches them and the native build embeds them; `assets/kits`, where asset-tooling writes, is a link to that folder. Nobody needs Blender to build or play the game.

`crates/mmorpg-presentation/placed-kits.json` registers a kit for both clients.

## Changing a model

[asset-tooling](https://github.com/moritzbrantner/asset-tooling) is the tool: a checkout beside this repository, with `bun install` done, Blender (`mise run setup:blender` there) and KTX-Software's `ktx`.

```sh
ASSET_TOOLING_BLENDER=<blender> bun kits/<kit>.ts                  # builds, checks the costs, writes the models
ASSET_TOOLING_BLENDER=<blender> bun kits/<kit>.ts --textures half  # a quick look, stays in target/kits
```

Commit the recipe and the models together. Files there are named by their contents, so a changed piece adds only itself. Do not commit pictures of the models. `bun test kits/test/<kit>.test.ts` builds a kit and checks it. Rocks also need `bun scripts/install-coacd.ts` in asset-tooling, and kits with scans its `git lfs pull`, as their guides say. CI does not build kits; `web/tests/<name>.test.ts` checks the finished models.
