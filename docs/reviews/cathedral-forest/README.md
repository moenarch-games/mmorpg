# Cathedral conifer forests (#1302)

Greyhaven's designed conifer and mixed forests with the pines kit's old-growth giants
(30–40 m spruces, silver firs and Scots pines) towering over the nature kit's conifers, composed
by `crates/mmorpg-presentation/examples/export-cathedral-forest.rs` into
`content/greyhaven/dressing/cathedral-forest.json` (art direction #1298). Native client,
1440×900, the zone's own hour, from `cargo test --release -p mmorpg-client --lib
review_pose_shots -- --ignored` with `MMORPG_REVIEW_POSES` set to the three poses below.

| Pose | Shot |
| --- | --- |
| `cathedral-crown-pines`: Crown Pines' densest stand from 50 m off | ![Crown Pines](crown-pines.jpg) |
| `cathedral-westmere`: a Westmere Woods stand from its edge | ![Westmere Woods](westmere.jpg) |
| `cathedral-greyfang`: Greyfang Pines' giants on the slope | ![Greyfang Pines](greyfang.jpg) |

What the composition places (counts from the committed export): 317 giants, 238 pole-stage
spruces, 176 young spruces and 35 snags; 87 pine logs, 84 stumps and 13 upturned root plates;
2,735 needle-litter patches, 575 fern and 409 bracken patches, 118 mossy stone groups, 69 moss
mats, 56 root spreads, 49 branch scatters and 35 small mushroom clusters. The 950 trees and
pieces of fallen wood collide as their art (colliders 100 000 to 100 949); the floor is
walk-through. No frame time was measured.
