# Settlement props

What stands about in Greyhaven's villages: tables, benches, stalls, crates, barrels, fences, crops, a well, a cart, lanterns, signs and the like, each `settlement.props.<name>`. `content/greyhaven/dressing/` places them.

asset-tooling tests its fences, crates and furniture on this kit, and the [marshal's house](greyhaven-marshal-house.md) takes from its recipe, so what defines it is there: the full guide with every prop, its size and its boxes is [`settlement-props.md`](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/settlement-props.md), beside the build script and the recipe.

- **Build:** `ASSET_TOOLING_BLENDER=<blender> bun kits/settlement-props.ts`. In asset-tooling, first run `git lfs pull --include="assets/authored/**"`.
- **Models:** `web/public/kits/settlement.props`.
