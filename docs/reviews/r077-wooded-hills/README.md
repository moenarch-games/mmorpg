# r077 · Wooded hills and workings

This offline regional build follows the owner's revised direction for [#1402](https://github.com/moenarch-games/mmorpg/issues/1402). Two quarries cut into wooded slopes. Each of the two charcoal workings has kiln mounds, stacked timber, a drying shelter and nearby coppice. Five branches of haul track connect the four sites and reach the Westmere Woods and Southwood borders. Both approaches stop inside r077. The atlas records no trunk road through the region.

![One of the hillside quarries and its haul track](quarry.jpg)

## Inspect the region

From the repository root, use the game's fetched asset kits and the atlas's locked environment.

```sh
scripts/fetch-bundles.sh
uv run --locked content/world/authoring/atlas.py r077-candidate --public web/public
bun install --cwd web --frozen-lockfile
bun web/scripts/r077-review/build.ts artifacts/world-atlas/r077
```

Open `artifacts/world-atlas/r077/explore.html` directly. Select a working, orbit or zoom, open the regional map, or follow a track at ground level or from above. Select **Spline detail** to orbit the bend that moved farthest during fitting, then **Compare grid route and spline** to inspect both centrelines. The page carries its own model, maps and viewer. `region.glb` also opens in Blender. Omitting `--public` builds the basic landscape without the optional limestone and bush kit instances. The kit adapter uses solid mesh geometry and vertex colour. Textured leaf cards are omitted.

![Charcoal working with kiln mounds, timber shelter and stacks](charcoal.jpg)

[View the regional map](map.png).

![A grid-routed bend and its fitted haul track](track-fit.png)

## How the ground determines the works

The generator samples the shared atlas polygon and bilinearly interpolates the continent's 40 m elevation lattice to a 10 m review lattice. It retains the atlas water and precipitation fields. The candidate covers 1.345 km² and rises from 275 to 383 m.

Quarries require dry ground and a measurable rise behind the track approach for a working face. Charcoal sites need gentler grades and nearby dry woodland for coppicing. An eight-neighbour least-cost search penalizes wet ground, slope and elevation change and rejects steps above an 18% grade. The grid route guides a cubic Hermite spline with shared tangents. The fit keeps working entrances, junctions and portal endpoints fixed. It adds control points where the wide bends would enter water, leave the region or exceed the sustained grade limit. The map, exported track mesh, vegetation clearance and camera tour all use the same spline samples, at most one metre apart. The site floors blend back into the hillside. A separate verifier reads the finished track graph, checks both border approaches, containment and water avoidance, and measures the grade again after cutting the working floors.

The example uses work-placement seed 77 and scenery seed 733177. Use `--seed` and `--vegetation-seed` to change those layers independently. They are separate from the atlas spatial anchor at (−1000, 900) m.

## Review evidence

| Measurement | Result |
| --- | ---: |
| Shared atlas polygon area, measured with GEOS | 1,345,010 m² |
| Unique haul track | 2,818.8 m |
| Steepest 10 m run along the final centreline | 18.93% |
| Steepest local segment between adjacent spline samples | 24.26% |
| Ground-height samples changed to form working floors | 70 |
| Trees and coppice stools | 10,555 |
| Placed limestone and bush kit instances | 97 |

The terrain mesh is clipped to the actual atlas polygon, and the quarry terraces and charcoal mounds have continuous outlines. Two bakes produced the same artifact hashes. All five centrelines are simple and meet only at declared junctions. GEOS checked the four working footprints against the atlas polygon. A separate read of the exported GLB found zero road surface outside the region or overlapping water. Across the branches, the 95th-percentile angle between consecutive 5 m chords fell from 23.8° to 5.6° when sampled every half metre. The glTF validator reported zero errors and warnings on the core format. The offline browser loaded the instancing extension and exercised working selection, regional map and track tour. These checks cover geometric consistency. In-game traversal, harvesting, player collision and cross-zone handoff remain open.

`candidate.json` records atlas and kit identities, seeds, site coordinates, border approaches, metrics and SHA-256 digests. `terrain.json` contains the graded rectangular heightfield and region rings in atlas centimetres. Its rectangular halo supports interpolation at the boundary. `tracks.json` records the centreline samples in world metres with Y up. The review camera uses those heights. The live game continues to use its accepted zone content.
