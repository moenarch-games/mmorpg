# This game's own models

Models that only this game uses are made here. What several games share comes as releases through [`scripts/bundles.json`](../scripts/bundles.json).

| Kit | What it is | Built by |
| --- | --- | --- |
| [`greyhaven-workings`](greyhaven-workings.md) | traps, breakables, practice targets, the quarry, camps, stockades, watchtowers, wheat, Ice Walls and Earth Pillars | `greyhaven-workings.ts` |

The recipes are in `recipes/`. The finished models are committed in `web/public/kits/<name>.kit`, where the browser fetches them and the native build embeds them; `assets/kits`, where asset-tooling writes, is a link to that folder. Nobody needs Blender to build or play the game.

`crates/mmorpg-presentation/placed-kits.json` registers a kit for both clients.

## Changing a model

[asset-tooling](https://github.com/moritzbrantner/asset-tooling) is the tool: a checkout beside this repository, with `bun install` done, Blender (`mise run setup:blender` there) and KTX-Software's `ktx`.

```sh
ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-workings.ts                  # builds, checks the costs, writes the models
ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-workings.ts --textures half  # a quick look, stays in target/kits
```

Commit the recipe and the models together. Files there are named by their contents, so a changed piece adds only itself. Do not commit pictures of the models. CI does not build kits; `web/tests/<name>.test.ts` checks the finished models.
