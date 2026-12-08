# Greyhaven art direction

**Half painterly, half grounded** (owner, 2026-12-08; Atlas 6.3.i1727, answering 6.3.i1722). A
naturalistic old-growth forest lit like a painting: forms, materials and atmosphere stay
believable, while the light is designed. Every form has a warm sunlit side and a cool shaded side,
leaves glow when the sun is behind them, and the distance recedes into cool haze. Saturation stays
at about neutral and is never pushed in the shade, so the frame reads as colour and value masses
rather than noisy texture. Characters and things you can use always read against the world.

The look is data: [`content/greyhaven/looks/greyhaven.json`](../content/greyhaven/looks/greyhaven.json)
(`mmorpg_presentation::look::Look::greyhaven`) over Greyhaven's hour curves
(`mmorpg_presentation::lighting`, `grading`, `mist`). The native client, the WebGPU page and the
WebGL 2 page draw it on every graphics preset. Bloom and the occlusion's reach apply only where a
preset draws them, and WebGL 2 has neither. The review switch `MMORPG_LOOK` draws the other looks
of the [art-direction review](reviews/art-direction/README.md) (and `base`, the look before this
one) for comparison, never as a setting.

![The look at the Wolfrun ruins](reviews/art-direction/final-arch.jpg)

## Palette

![Palette swatches](images/art-direction-palette.png)

Measured from the shipped look's arch, glade and path frames (high, 1080p): the median colour of
each class of pixels by hue, saturation and value. They are targets for what the frame should read
as, not albedo values to paint.

| Swatch | Role | Where |
| --- | --- | --- |
| `#5f7640` | sap green | sunlit and backlit leaves, lit grass |
| `#2f3e2a` | olive | leaves and undergrowth in shade (the frame's commonest tone) |
| `#112219` | canopy shade | the darkest value by day: under trees, never pure black |
| `#bebbb5` | warm stone | sunlit stone and bark highlights |
| `#3d4341` | cool stone | stone and bark in shade |
| `#5c523d` | earth | paths, bare ground, roots |
| `#cc9e6d` | golden light | low sun through the gate, sun halo, warm haze |
| `#576f81` | sky | clear sky and the cool aerial distance |
| `#2a3639` | cool shade | blue-slate shade on stone and ground |

The greens run from sap (sunlit, backlit leaves) through olive (leaves in shade) to a deep
blue-green (canopy shade). Stone and bark are warm grey in sun and cool grey in shade, never
saturated. Light is amber; shade is cerulean to slate. The sky is a clear, slightly hazy blue that
turns peach at the horizon in golden hour. Saturated colour is kept for what matters: characters'
clothing, interactables, flowers, fire and magic.

## Value structure

- **Three planes.** Sunlit ground and foliage carry the frame (upper mid-tones), shade sits a
  clear step lower (lower mid-tones, never black by day), and the sky and backlit leaves are the
  highlights. The grade's midtone contrast is a little above neutral (1.07). The shadows have no
  lift, so shade is deep but keeps colour.
- **Shade is colour.** The sky (1.3×) and a cool blue bounce (1.4×, tint 0.68, 0.82, 1.18) fill
  shadows with cool light rather than grey. Ambient occlusion reaches a little wider (1.4× radius,
  1.2× thickness) to model forms in shade as broad soft masses.
- **No speckle.** Saturation is neutral in the shadows (0.98) and only slightly up in the
  midtones (1.05 by day, 1.1 at golden hour); the ground and rock tints are close to neutral.
  Texture detail must not read as coloured noise at play distance (see Texture detail).
- **Night** stays readable: a little brighter exposure than the curve (+0.1 stop at night), a cool
  temperature and lower saturation (0.88); lights and fire carry the warm accents.

## Light temperature by hour

The sun is tinted amber over the physical sunlight (sun tint 1, 0.885, 0.72), so its warmth is the
light's, not the white balance's. Shade stays cool at every hour.

| Hour | Sun | Shade and sky | Grade |
| --- | --- | --- | --- |
| Morning and afternoon (sun above 30°) | warm white, faint wide halo | cool blue fill, clear sky | neutral temperature, saturation 1.03 |
| Golden hour (sun 4–30°) | amber, strongest and tightest sun glow, backlit leaves glow | cerulean shade, peach horizon | temperature +0.016, saturation 1.07 |
| Dusk and night (sun below the horizon) | moonlight, pale blue | deep blue-slate; torches, windows and fireflies are the warm notes | temperature −0.038, saturation 0.88 |

Inside the Wolfrun ruins' canopy the forest grade applies at 0.85 of its strength, so the woods
stay greener and darker than the open vale without turning murky.

## Haze and mist

- **Distance fog** is cool (tint 0.87, 0.955, 1.09) and a little thicker than before (visibility
  ×0.68). Depth comes from value and temperature falling off with distance, not from a white veil.
- **Sun glow** in the fog is moderate (×1.3, slightly wider), amber at golden hour.
- **Ground mist** is thinner (density ×0.75) and slightly warm, so it sits in hollows and the
  distance and does not wash out the foreground or characters.

## Material response

- **Leaves:** matte (roughness 1, no sheen), tinted from lime towards sap and olive (0.9, 0.99,
  0.7), and strongly translucent against the sun (×1.8 transmission and forward scatter).
- **Bark, roots and rock:** close to their own colour, slightly cooler and darker (0.94, 0.93,
  0.9).
- **Moss on kit stone** (#1745): the look's colour, linear (0.052, 0.092, 0.042), a muted olive
  that reads between sap and olive under the amber sun, in place of the kit descriptors' yellower
  one; where the kit's mask and the up-facing surface put it.
- **Ground:** close to its own colour, slightly desaturated towards earth (0.92, 0.91, 0.855).
- **Characters and their equipment** are not shifted: their own colour and value carry them.
- Physically based throughout (render-engine's standard material): believable albedo (no pure
  white or black), roughness that tells materials apart, metal only where it is metal.
- **Bloom** only on what is bright (threshold 0.92, intensity 0.12): fire, magic, sunlit sky,
  backlit leaves. Never a full-frame glow.

## Foliage style

- **Trees and bushes:** clumped alpha-cut leaf cards over a canopy shell, with the canopy shell
  and card-free crowns in the far levels (the nature library's current approach). Cards are
  painted as leaf clusters with soft internal shading, not photographic single leaves, so they read
  as masses at a distance and as leaves up close.
- **Backlight** is part of the style: leaf materials keep translucency, and bent normals keep
  their lighting consistent on both faces.
- **Ground cover:** grass as blades (render-engine's procedural grass field, #1760: short meadow
  grass, tall drifts, tussocks and dry patches, to 60–120 m by preset, the ground under it in its
  colour), ferns and flowers as cut-out card clumps (the forest-floor and meadow kits), drawn to
  60 m at most. Density should read as a lush floor without hiding characters'
  feet; flowers are where colour accents live.
- **Not** individual geometry leaves, and not puffy stylised blobs.

## Texture detail and polygon budgets

Textures carry material (bark grain, stone blocks, moss patches) in **large, readable shapes with
restrained high-frequency detail**. Paint out or soften high-contrast speckle and colour noise in
albedo; let normal maps carry fine relief. Detail normals and moss or wetness masks are welcome
(see Techniques). KTX2, power-of-two, at most 2048 px per texture and 1024 px per normal map
(asset-tooling kit standard).

| Asset class | LOD0 triangles | Texture | Notes |
| --- | --- | --- | --- |
| Character, player (humanoid, with garments) | about 15,000 at full detail (owner, 2026-12-08; asset-tooling #1003) | shared garment library | one rig and shared clips; garments are data; the dressed figure (body and worn garments) switches levels as a whole (#1735) |
| Character, townsfolk (resident) | about 8,000 at full detail (owner, 2026-12-08; asset-tooling #1003) | shared garment library | as players; drawn in crowds |
| Creature | about 500–3,700 (the wildlife kit: crow 536, stag 3,667) | plain colour or a small atlas | silhouette from geometry, readable gait |
| Tree | up to about 7,200 (the broadleaf); other species below | shared bark and leaf atlases | cards over a canopy shell; card-free hull far |
| Bush | about 700 | shared leaf atlas | cut-out cards over a core |
| Rock | about 2,000 | baked colour, normal and roughness at 1024 px, smaller per level | convex-hull collision |
| Small prop | up to about 2,000 | shared kit atlas | |
| Modular piece (walls, ruins) | up to about 1,000 | shared kit atlas, tiling | |
| Hero object (arch, gate, monument) | up to about 9,000 | own 2048 | |
| Ground cover patch | at most half in its `lod1` | shared atlas | to 40 m full, 60 m reduced, then none |

**LOD chains for low- and mid-tier PCs** (asset-tooling #960, default policy): every kit asset drawn
in numbers ships LOD0 and LOD1–LOD3 at about 50 %, 25 % and 10 % of LOD0's triangles, plus an
impostor or billboard level for vegetation and small far props. A level exists only if it has at
most half the triangles of the one before. The descriptor declares each level's triangles, its
screen-size switch and its intended tiers: high = RTX 3060 Ti at 1080p/60, mid = GTX 1660 class at
1080p/60, low = Radeon 680M class at 720p/30. The silhouette must hold at each switch distance;
skinned assets keep their weights, sockets and clips on every level; no level changes gameplay
geometry (collision, hurt or strike volumes).

**Characters switch early** (owner decision 2026-12-08, asset-tooling #1002): lod1 at about 5 m,
lod2 at about 10 m, lod3 at about 20 m, a lod4 of about 600 triangles at about 40 m and a far
impostor beyond about 80 m. Both clients read the switches from the body's `lodChain`
(`humanoid-body-lods-v1`) and every piece's levels from its `<variant>.lods` glTF, so a
republished chain moves them without a code change (#1735). The levels #995 published first
switch at 12 / 28 / 56 m at the policy's 60° reference: the Ranger 30,750 → 14,960 / 7,328 /
2,419 triangles, the Warden in plate 48,427 → 23,542 / 11,300 / 4,467, a farmer 26,588 → 12,928 /
6,176 / 2,184.

## Readability

- **Characters** are never tinted by the look, and keep a clear value and colour separation from
  their background: their clothing is more saturated than the forest, and a player or creature in
  shade must still read in silhouette at play distance (the shade's cool fill, never black, is what
  guarantees it). Faction and class read from colour blocks and silhouette, not texture.
- **Interactables** (gatherables, doors, chests, quest givers, climbable holds) carry a saturated
  or warm accent the forest lacks, or a light source, so they stand out by colour and value before
  any UI highlight. Never hide them in foliage of the same value.
- **Danger and magic** glow (emissive, bloom where drawn) in colours the world doesn't use.
- Check readability at the four Wolfrun ruins review poses, the four Greyhaven Outpost ones
  (`outpost-*`) and at dusk, where it is weakest.

## Areas in the look

The look itself is global; an area is brought into it through its own data, never a new system:
authored mist in `content/greyhaven/mist.json` (few volumes: each costs every lit fragment in
view), ambient-life sites in `content/greyhaven/ambient-life.json`, presentation-only animals
(`mmorpg_presentation::ambient`) and ground cover and dressing from the existing kits, composed by
an authoring script under `content/greyhaven/authoring/`.

| Area | Mist volumes | Ground | Review |
| --- | --- | --- | --- |
| Wolfrun ruins (the testbed, #1693, #1706, #1713) | 3 | `wolfrun_ruins.py` | [ruins atmosphere](reviews/ruins-atmosphere/README.md) |
| Greyhaven Outpost (#1737) | 3 | `outpost_ground.py` | [Outpost in the look](reviews/outpost-style/README.md) |
| Stillwater Lake (#1750) | 3 | `stillwater_shore.py` | [Stillwater in the look](reviews/stillwater-style/README.md) |

By water the banks are lush and wet at the waterline in broken patches, never a ring, so stones and
open water meet the bank between them and the shore keeps its line in the reflection; haze lies on
the water and stops short of the banks.

In a settlement the lanes stay trodden bare, the backs of the houses, the walls' feet and the banks
are lush, flowers are small drifts at the house fronts, and only short grass grows round the posts
where people stand, so feet and faces read.

## Techniques the direction would need, in order

Each is its own follow-up (#1722's list, ranked for this direction); only the first has begun:

1. **Detail normals and moss and wetness masks** on bark, stone and ground: the grounded half's
   believability up close, without albedo speckle. The Wolfrun ruins' and the shrine's stone
   draw detail normals and moss from their kits' `surfaceDetail` blocks on every backend
   (#1745, [review](reviews/surface-detail/README.md)); bark, ground and wetness follow as kits
   declare them.
2. **Coloured shadow tint in the grade** (render-engine's grade sections are scalar today), so
   shade can be cooled without more blue bounce light.
3. **Better occlusion or GI in shade** (higher-quality ambient occlusion, or a cheap bounce), so
   deep shade keeps form.
4. **Volumetric light under the canopy** beyond the authored mist and shafts.
5. **Grass density at realistic scale**, once the grass rework (#1719) makes it affordable.
6. **A painted, stylised sky treatment** for golden hour and night (the painterly half's
   backdrop).
7. **Soft edge darkening** (subtle, not outlines) on characters and interactables, for
   readability.

Not for this direction: hard outlines, banded toon shading, Kuwahara-style brush filtering and
fully hand-painted textures (painterly or storybook only).
