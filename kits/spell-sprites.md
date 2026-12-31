# The spell effects

What a spell shows is particles, light and glowing shapes the shared presenter lays out, not models. Both clients draw the same ones: render-engine's GPU particles in the native client and on WebGPU, three-lighting's port of them on WebGL 2.

| Part | Where |
| --- | --- |
| What each spell does, by its school: how it leaves the hand, flies, bursts and ends | [`units/spell_fx.rs`](../crates/mmorpg-presentation/src/units/spell_fx.rs) |
| What lasts: channels, wards, conditions, an enemy's telegraph, marks at the feet | [`units/effects.rs`](../crates/mmorpg-presentation/src/units/effects.rs) and `effects/paint.rs` |
| Marks on the ground, lightning, hoops, shafts of light: one mesh a frame | [`units/effect_mesh.rs`](../crates/mmorpg-presentation/src/units/effect_mesh.rs) |
| The particles, one emitter a kind | [`spell_particles.rs`](../crates/mmorpg-presentation/src/spell_particles.rs) |
| Arrows, knives, the vines and ice that hold a unit | the [`spell-effects`](spell-effects.md) kit ([`units/kit_effects.rs`](../crates/mmorpg-presentation/src/units/kit_effects.rs)) |

- Every size comes from the ability's data, so a mark is as large as what the zone strikes.
- An enemy's telegraph is always the same orange with teeth that point in. The front that runs out from the middle meets the edge as the blow lands. The viewer's own placed spell has a smooth ring in its school's colour with marks that point out.
- Reduced motion keeps the telegraphs, blocks and hits and leaves the rest out.
- To see one, stage it: `MMORPG_SPELL_SHOTS=<dir> MMORPG_SPELL_ONLY=frost-nova heavy --gpu cargo test --release -p mmorpg-client --lib spell_shots -- --ignored --nocapture`. `MMORPG_SPELL_BENCH=<frames>` times a fight with every effect at once instead.

## Sprites

`web/public/effects/spells/*.png`, 1.1 MB, made by [`recipes/spell-sprites.py`](recipes/spell-sprites.py) from two CC0 sources it downloads: [Unity Labs' VFX image sequences](https://unity.com/blog/engine-platform/free-vfx-image-sequences-flipbooks) (fire ball, flames, explosion, wisp) and [Kenney's Particle Pack](https://kenney.nl/assets/particle-pack) (lightning, star). The ice and bone splinters are drawn by the recipe.

```sh
uv run kits/recipes/spell-sprites.py
```
