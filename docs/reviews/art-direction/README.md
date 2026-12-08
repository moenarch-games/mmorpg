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
