# Art direction: three looks at the Wolfrun ruins (#1722)

Atlas Question 6.3.i1722, **which art direction?** The Wolfrun ruins (#1693, #1706, #1705, #1713)
at the arch, glade, path and dusk review poses, in Greyhaven's shipped look and three contrasting
looks. Every look uses only what the renderer already has: tone mapping, an exposure offset, the
colour grade at day, golden hour and night, the sun, sky, bounce and moon light, the distance fog,
the ground mist and their sun glow, bloom, the ambient occlusion's reach and colour shifts of the
nature library's leaves, wood and rock and of the ground. The looks are data
(`content/greyhaven/looks/<name>.json`, `mmorpg_presentation::look`) behind a review-only switch,
`MMORPG_LOOK=painterly|grounded|storybook` on the native client; the shipped look and the
player's settings are unchanged.

Each sheet: Greyhaven (top left), painterly (top right), grounded (bottom left), storybook
(bottom right); native client, graphics preset high, 1920×1080 per frame.

| Pose (hour) | Sheet |
| --- | --- |
| Arch (17.6, low sun through the gate) | ![arch](arch.jpg) |
| Glade (12.5) | ![glade](glade.jpg) |
| Path (15.5) | ![path](path.jpg) |
| Dusk (18.75) | ![dusk](dusk.jpg) |

## The looks

**A. Painterly / stylised** (`painterly.json`). *Intent:* a painted illustration. The sun is warm
(amber-gold, `sunTint` 1, 0.84, 0.62) and the shade is cool: twice the sky light and a strong
blue-violet bounce lift the shadows off black into coloured masses, so every form has a warm and a
cool side. Values are simplified into a few broad planes (softer midtone contrast, compressed
highlights, a wider, softer occlusion), colour is saturated (ACES, saturation up most in the
shadows), leaves are matte and pushed towards sap and yellow greens and glow strongly when backlit,
and a wide sun halo and cool aerial haze turn the distance into a flat backdrop. *Palette:* sap
green, yellow-green, warm stone, amber light, cerulean and violet shade. *For assets:* textures
should carry big colour shapes, not photographic noise (the saturation boost exaggerates speckle in
today's ground and rock textures); hand-painted or gradient-mapped albedo at lower texel density;
moderate polygon budgets with strong silhouettes; foliage as clumped leaf cards or canopy shells
with painted, softly shaded clusters rather than individual leaves.

**B. Grounded / naturalistic** (`grounded.json`). *Intent:* a restrained, photographic old-growth
forest. AgX's natural highlight roll-off, near-neutral daylight with only a little warmth at golden
hour, weaker sky and bounce fill so shade falls off into deep, slightly green-brown shadow and the
sunlit patches carry the frame; muted olive greens, greyer bark and stone, thicker distance fog for
atmospheric depth, a tight sun glow, bloom only on what is truly bright. *Palette:* olive and moss,
grey-brown bark, lichen grey, cool blue-grey distance, near-black shade. *For assets:* the most
demanding: physically plausible albedo and roughness, high texel density and detail normals up
close (bark, moss, stone), more polygons in silhouettes and roots, foliage with many alpha-cut leaf
cards or geometry, real ground clutter. Deep shade hides little, so dark scenes need careful
readability lighting (point lights, rim).

**C. Storybook / whimsical** (`storybook.json`). *Intent:* a bright picture-book glade. High key by
exposure and fill rather than lifted blacks: most of a stop brighter, a much brighter sky and a
strong rose-lavender bounce, so shade reads as pastel colour; gentle contrast, candy-bright spring
greens, warm light wood, stone and earth (the stone turns rosy), a light energy-conserving bloom
over the whole frame and a wide peachy halo, thin rosy mist, shallow occlusion. Nights stay
readable, violet-blue; fireflies and emissive accents glow through the bloom. *Palette:* spring
green, butter yellow, rose stone, peach light, lavender shade, powder-blue sky. *For assets:* low
texture detail (flat or softly graded albedo, little normal detail), rounded, chunky, low-to-moderate
polygon shapes, exaggerated proportions; foliage as puffy canopy blobs or few large cards; bright
accents (flowers, lanterns, mushrooms) carry the frame.

Measured palette (six dominant tones over the arch, glade and path frames, most common first),
showing each look's value key: Greyhaven `#383f34 #2c332b #55594e #3b4837 #4b4c40 #828279`;
painterly `#3b413b #2a3a33 #4a4e3c #324d39 #5c634a #a1a07d`; grounded `#1e2621 #090f0b #2b352f
#3b3e37 #5b5d53 #909190`; storybook `#595c52 #4d554b #7e7b6a #676b57 #625e57 #a09f89`.

Readability: the stags at the arch and the glade's animals stay distinct in every look; grounded's
deep shade is the weakest for characters standing in shadow, storybook's lifted shade the
strongest.

## Would need (not built here)

- **Painterly:** coloured shadow tint in the grade (render-engine's grade sections are scalar, so
  cool shade comes only from the light), screen-space outlines or edge darkening, a painted or
  stylised sky, stylised water, brush-like texture filtering (Kuwahara-style) and per-kit
  hand-painted textures; a true rim light.
- **Grounded:** volumetric light under the canopy beyond the authored mist, higher-quality
  ambient occlusion or GI in shade, micro-detail (detail normals, moss and wetness masks),
  realistic grass density (#1719's no-grass timings show its cost).
- **Storybook:** outlines, soft toon (banded) shading, a painted gradient sky, stylised water,
  coloured shadow tint as above, saturated emissive accents in the kits.

## Frame time

`outpost_frame_time` (release), RTX 3060 Ti, Vulkan, 1920×1080, preset high, median GPU ms over
frames 41–120 of 120 per view, one process for all four looks
(`MMORPG_PROFILE_LOOKS=default,painterly,grounded,storybook`), under the machine's GPU lock, on
main at 4c0d2f84. The arch row is a second run (the first was disturbed by another GPU process),
which timed Greyhaven twice (21.81, 21.75).

| Pose | Greyhaven | Painterly | Grounded | Storybook |
| --- | ---: | ---: | ---: | ---: |
| Arch | 21.81 | 21.74 | 21.75 | 21.72 |
| Glade | 24.83 | 24.70 | 24.71 | 24.70 |
| Path | 18.17 | 18.20 | 18.17 | 18.20 |
| Dusk | 11.96 | 11.96 | 11.96 | 11.96 |

The looks change no pass and no draw: every pose is within 0.15 ms across looks, run-to-run noise.
The arch and glade are over the 16.7 ms budget on high in every look, as on main (#1719 takes up
the ruins' cost).

Reproduce (shots land as `frame-<pose>@<look>.png`):

```sh
P=wolfrun-ruins-arch,wolfrun-ruins-glade,wolfrun-ruins-path,wolfrun-ruins-dusk
MMORPG_PROFILE_REVIEW_POSES=$P MMORPG_PROFILE_VIEW=$P MMORPG_PROFILE_LOOKS=default,painterly,grounded,storybook \
MMORPG_PROFILE_QUALITY=high MMORPG_PROFILE_SIZE=1920x1080 MMORPG_PROFILE_FRAMES=120 MMORPG_PROFILE_SHOTS=out \
cargo test --release -p mmorpg-client --lib outpost_frame_time -- --ignored --nocapture
```

Not covered: the browser (the WebGL 2 and WebGPU pages draw Greyhaven's look only), medium and low
presets, characters' own materials (deliberately unshifted, so they keep reading against the world)
and the monuments kit's stone and other props, which take only the light and grade.

## Blends between painterly and grounded (#1727)

The owner's answer to 6.3.i1722: **something between A and B.** Two blend candidates, each a look
file beside the others (`MMORPG_LOOK=blend-painterly|blend-grounded`), art-directed rather than
averaged: both keep painterly's warm sun against cool sky and blue bounce and its backlit leaves,
and take grounded's restraint in saturation, its deeper shade and its atmospheric depth; neither
boosts the shade's saturation or tints the ground and rock away from their own colour, which is
what made the textures' speckle loud in A. Characters' own materials stay unshifted, as before.

Each sheet: A painterly | blend painterly-leaning | blend grounded-leaning | B grounded; native
client, preset high, 1920×1080 per frame, one process for all four looks (the JPGs are half
size).

| Pose (hour) | Sheet |
| --- | --- |
| Arch (17.6) | ![arch](blend-arch.jpg) |
| Glade (12.5) | ![glade](blend-glade.jpg) |
| Path (15.5) | ![path](blend-path.jpg) |
| Dusk (18.75) | ![dusk](blend-dusk.jpg) |

**Blend, painterly-leaning** (`blend-painterly.json`, about ⅔ A). *From A:* the amber sun
(`sunTint` 1, 0.86, 0.66) against 1.5× sky and a strong blue bounce, so shade is a cool colour
mass; matte, sap-green leaves glowing when backlit (2×); the wide sun halo; broad, soft value
planes (wide occlusion, gentle midtone contrast). *From B:* Greyhaven's hue-stable tone mapping
instead of ACES, saturation only a little above neutral and none added in the shade, no lifted
blacks, a thinner ground mist so the cool haze sits in the distance, leaves sap green rather than
lime, neutral ground and stone. Reads as a painted scene with photographic restraint.

**Blend, grounded-leaning** (`blend-grounded.json`, about ⅓ A). *From B:* AgX's natural roll-off,
saturation below neutral, olive greens, grey bark and stone, most of B's distance fog, shade that
falls off deep, bloom only on the brightest light. *From A:* a warm sun (1, 0.91, 0.78) against a
cool blue sky and bounce, so the shade reads cool rather than green-brown murk, and leaves that
glow when backlit (1.6×). Fill and exposure sit a little above B's, so animals and characters in
shade stay readable (B's weakest point, at the glade and dusk most). Reads as a naturalistic forest
with a painter's light.

Speckle: at the glade's ground, A's red-yellow flecks under the shade-saturation boost are gone in
both blends; the grounded-leaning blend's ground shows the textures' pale flecks about as B does.
Frame time is unchanged by construction (the looks change no pass or draw, see above); this run
shared the GPU with another process, so its timings are not reported.

Reproduce: the command above with
`MMORPG_PROFILE_LOOKS=painterly,blend-painterly,blend-grounded,grounded`.

## Shipped: half painterly, half grounded (#1727)

The owner, after the two blends: "I think we can really go half half between the styles. I'm torn
between the leaning styles, so I think that going 50:50 is the solution." Greyhaven's look is now
`greyhaven.json`, between the two blends: Greyhaven's tone mapping (which the WebGL 2 page draws
too), the warm sun and cool fill of both, matte leaves backlit at 1.8×, saturation at about neutral
and none added in the shade, deeper shade without lift, a cool distance fog a little thicker than
before and a thinner ground mist. Every backend and preset draws it by default
([`docs/ART_DIRECTION.md`](../../ART_DIRECTION.md) is the style guide); `MMORPG_LOOK=base` draws
the look before.

Each sheet: blend painterly-leaning | Greyhaven 50:50 (shipped) | blend grounded-leaning; native,
preset high, 1920×1080 per frame, one process (JPGs half size).

| Pose (hour) | Sheet |
| --- | --- |
| Arch (17.6) | ![arch](final-arch.jpg) |
| Glade (12.5) | ![glade](final-glade.jpg) |
| Path (15.5) | ![path](final-path.jpg) |
| Dusk (18.75) | ![dusk](final-dusk.jpg) |

Frame time before (`base`) and after (`default`), `outpost_frame_time` (release), RTX 3060 Ti,
Vulkan, 1920×1080, preset high, median GPU ms over frames 41–120, in the same process as the two
blends (`MMORPG_PROFILE_LOOKS=base,blend-painterly,default,blend-grounded`):

| Pose | Before | After | Blend painterly | Blend grounded |
| --- | ---: | ---: | ---: | ---: |
| Arch | 19.80 | 19.75 | 19.76 | 19.87 |
| Glade | 23.28 | 23.32 | 23.32 | 23.30 |
| Path | 16.65 | 16.68 | 16.65 | 16.71 |
| Dusk | 11.94 | 11.89 | 11.91 | 11.90 |

As in #1722, a look changes no pass or draw: within 0.06 ms per pose, run-to-run noise.
