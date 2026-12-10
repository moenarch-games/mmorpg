# r077 · Wooded hills and workings

This offline regional build follows the owner's revised direction for [#1402](https://github.com/moenarch-games/mmorpg/issues/1402). Two quarries cut into wooded slopes. Each of the two charcoal workings has kiln mounds, stacked timber, a drying shelter and nearby coppice. Five branches of haul track connect the four sites and reach the Westmere Woods and Southwood borders. Both approaches stop inside r077. The atlas records no trunk road through the region.

A small working town stands on one of those tracks. Four houses, a forge, a storehouse and a timber hall face a connected street and stone square. On the other side of the district, a footpath branches from the haul road into a limestone cave. A second trail winds around the hill and climbs to its summit.

![Houses, workshops and residents around the stone square](town.jpg)

## Inspect the region

From the repository root, use the game's fetched asset kits and the atlas's locked environment.

```sh
scripts/fetch-bundles.sh
uv run --locked content/world/authoring/atlas.py r077-candidate --public web/public
bun install --cwd web --frozen-lockfile
bun web/scripts/r077-review/build.ts artifacts/world-atlas/r077
uv run content/world/authoring/check_r077_district.py artifacts/world-atlas/r077
```

Open `artifacts/world-atlas/r077/explore.html` directly. It starts at the town square.

- Pick a resident by name or click their figure. Each walks between a distinct door and the square and stops for conversation. Ask Dara, the steward, for the cave survey.
- Choose **Walk from town to the cave** to follow the connected streets and haul road. The distance slider moves along the route. For a shorter visit, choose **Cave mouth** and **Enter the cave**. Record the passage headroom from inside the chamber and deliver the field note to Dara. The survey lasts for the current review session.
- Select **Hill summit** and **Climb from the trail fork** to follow the surface route above the cave.
- Open the regional map to find the town, summit and cave in relation to both border approaches. **Spline detail** opens the bend with the largest measured departure from the grid route.

The page carries its own model, maps and viewer. `region.glb` also opens in Blender. Omitting `--public` builds the basic landscape without the optional limestone and bush kit instances. The kit adapter uses solid mesh geometry and vertex colour. Textured leaf cards are omitted.

![The limestone chamber and survey lantern](chamber.jpg)

![Charcoal working with kiln mounds, timber shelter and stacks](charcoal.jpg)

[View the regional map](map.png).

![A grid-routed bend and its fitted haul track](track-fit.png)

## How the ground determines the works

The generator samples the shared atlas polygon and bilinearly interpolates the continent's 40 m elevation lattice to a 10 m review lattice. It retains the atlas water and precipitation fields. The candidate covers 1.345 km² and rises from 275 to 383 m.

Quarries require dry ground and a measurable rise behind the track approach for a working face. Charcoal sites need gentler grades and nearby dry woodland for coppicing. An eight-neighbour least-cost search penalizes wet ground, slope and elevation change and rejects steps above an 18% grade. The grid route guides a cubic Hermite spline with shared tangents. The fit keeps working entrances, junctions and portal endpoints fixed. It adds control points where the wide bends would enter water, leave the region or exceed the sustained grade limit. The map, exported track mesh, vegetation clearance and camera tour all use the same spline samples, at most one metre apart. The site floors blend back into the hillside. A separate verifier reads the finished track graph, checks both border approaches, containment and water avoidance, and measures the grade again after cutting the working floors.

Town placement rotates the seven lots against surveyed haul-track vertices and screens them for dry land, footprint separation, foundation relief and street grade. The cave search reserves room for the arch, the hollow hill and its approach. The summit trail uses the haul roads’ cubic Hermite sampler, follows the finished hill triangles and stays within the dry corridor. At half-metre sampling or finer, its sharpest heading change is 9.1°. Its entrance connects to an exact track station. Routing uses three-dimensional vertices, so a path over the tunnel roof does not create a shortcut into the chamber.

The example uses work-placement seed 77 and scenery seed 733177. Use `--seed` and `--vegetation-seed` to change those layers independently. They are separate from the atlas spatial anchor at (−1000, 900) m.

## Review evidence

| Measurement | Result |
| --- | ---: |
| Homes, workplaces and hall | 7 |
| Residents with door-to-square routes | 7 |
| Square to chamber along the exported network | 1,407.4 m |
| Cave mouth / widest chamber | 4.52 m / 11.10 m |
| Maximum sampled summit trail grade | 37.08% |
| Shared atlas polygon area, measured with GEOS | 1,345,010 m² |
| Unique haul track | 2,818.8 m |
| Steepest 10 m run along the final centreline | 18.93% |
| Steepest local segment between adjacent spline samples | 24.26% |
| Ground-height samples changed to form working floors | 70 |
| Trees and coppice stools | 10,505 |
| Placed limestone and bush kit instances | 90 |

The terrain mesh is clipped to the actual atlas polygon, and the quarry terraces and charcoal mounds have continuous outlines. Two bakes produced the same artifact hashes. All five centrelines are simple and meet only at declared junctions. GEOS checked the four working footprints against the atlas polygon. A separate read of the exported GLB found zero road surface outside the region or overlapping water. Across the branches, the 95th-percentile angle between consecutive 5 m chords fell from 23.8° to 5.6° when sampled every half metre. The glTF validator reported zero errors and warnings on the core format. The offline browser loaded the instancing extension and exercised working selection, regional map and track tour. These checks cover geometric consistency. In-game traversal, harvesting, player collision and cross-zone handoff remain open.

The district checker reads the exported JSON and GLB independently. It reconstructs the road graph, checks shortest distance with FIFO label correction, projects building meshes into the region and shoots vertical rays through the finished surfaces. The walk samples have supporting geometry within 0.11 m. The cave centreline samples show 3.42 m minimum headroom, and all seven projected building footprints are disjoint, dry and inside the region.

`district.json` contains buildings, street geometry, resident identities and routes, cave geometry controls, climb samples and the square-to-chamber itinerary. Building interiors and the hill's multi-level collision are outside this review build. The closed building doors are destinations for residents. The cave can be entered.

`candidate.json` records atlas and kit identities, seeds, site coordinates, border approaches, metrics and SHA-256 digests. `terrain.json` contains the graded rectangular heightfield and region rings in atlas centimetres. Its rectangular halo supports interpolation at the boundary. `tracks.json` records the centreline samples in world metres with Y up. The review camera uses those heights. The live game continues to use its accepted zone content.
