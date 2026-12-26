# The Wolfrun ruins' ancient trees, grown with MTree (#1980)

![The ancient yew, oak and beech](ancient-trees.jpg)

Native client, preset high, looking north over the ruins: the yew on the left, the oak's
yellow-green crown behind the tomb, the beech on the right. The trees are asset-tooling's rolling
`greyhaven-old-growth` release after moritzbrantner/asset-tooling#1418.

```sh
MMORPG_PROFILE_POSE=-92,20,70/-98,14,45 MMORPG_PROFILE_VIEW=pose MMORPG_PROFILE_QUALITY=high \
MMORPG_PROFILE_SIZE=1920x1080 MMORPG_PROFILE_FRAMES=90 MMORPG_PROFILE_SHOTS=out \
cargo test --release -p mmorpg-client --lib outpost_frame_time -- --ignored --nocapture
```
