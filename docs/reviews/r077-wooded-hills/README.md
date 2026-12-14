# r077 · Wooded hills and workings

This offline regional build follows the owner's revised direction for [#1402](https://github.com/moenarch-games/mmorpg/issues/1402). Two quarries cut into wooded slopes. Each of the two charcoal workings has kiln mounds, stacked timber, a drying shelter and nearby coppice. Five branches of haul track connect the four sites and reach the Westmere Woods and Southwood borders. Both approaches stop inside r077. The atlas records no trunk road through the region.

A small working town stands on one of those tracks. Four houses, a forge, a storehouse and a timber hall face a connected street and stone square. On the other side of the district, a footpath branches from the haul road into a limestone cave. A second trail winds around the hill and climbs to its summit.

![Street-level arrival looking toward the residents and timber hall](arrival.jpg)

![Houses, workshops and residents around the stone square](town.jpg)

## Modular houses and seasonally grown woodland

**Plan the hamlet** sends the cottage, longhouse and gabled house requirements to Asset Tooling’s Outpost planner in one batch. The planner lays out the wall modules, roof bays, chimney, footings and doors in metres. R077 fits those modules to the terrain, measures their projected hulls and connects their entrances to the haul road. **House form** selects one family or a mixture. **House seed** varies the wall openings. **Roof covering** selects the family's covering, timber shingles or slate. Choose **Apply** to commit an inspector edit. Each house exports as a standalone GLB with a replayable local part recipe. [Outpost house planner](https://github.com/moritzbrantner/asset-tooling/blob/agent/published-scene-composition/docs/outpost-house-recipe.md)

![The same Outpost longhouse with timber shingles and slate beside the haul road](modular-house.jpg)

With **House footprint → Main house only**, switching the mixed hamlet to slate changes the longhouse’s five roof sections and two verges. Its walls, door and footings keep their transforms. The neighbouring gabled house already uses slate and retains an identical GLB.

**Longhouse length** gives the longhouse four, five or six 2 m bays along the ridge (8, 10 or 12 m). The Outpost planner lays out the matching walls, openings, roof, floor and footings, then R077 checks the new footprint and access against the hillside. In a mixed hamlet the setting applies only to the longhouses. Saved graphs without a length keep the five-bay layout. The direct authoring CLI accepts the same choices as `--longhouse-length 8m|10m|12m`.

The furnished 8 m and 12 m runs reused the verified district's terrain and asset archives. The compact house fit at the original lot with 56 floor tiles. The extended house has 84 floor tiles. Its larger footprint moved the hamlet to another bench along the haul track. If the entrance sits off-centre, the furnishing fitter keeps a walk around the open door and the verifier checks routes from the entrance to each piece.

**House footprint → Covered work porch** adds a lower roof and two timber supports against the rear portion of a side wall. The new regional graph chooses this profile. Earlier house recipes and graphs retain their original outline. The main front door, its approach and the chimney constrain the attachment. The regional fitter reserves the projected house and porch together and checks the porch footings against the terrain.

![The new covered work porches on the two modular hamlet houses](house-extensions.jpg)

**House footprint → Enclosed side workroom** adds a 3 × 4 m room beyond the side wall, with a lower pitched roof and an internal doorway. Choose **Timber planks** to continue the floor through the 1.2 m opening. The hamlet fitter reserves the combined footprint and checks the new stone footings against the slope. The exported scene check traces a standing route from the original front threshold across the baked planks into the workroom, using the walls and other meshes to measure clearance. Standalone house recipes include the room and its passage in house-local metres. Choose **Side workrooms** to look into the extension from the passage. The direct authoring CLI accepts `--house-attachment side-workroom --house-floor planks`. [Outpost side workroom](https://github.com/moritzbrantner/asset-tooling/pull/1098)

The workroom boards extend just under the shared wall's exposed plinth face. The socles beneath that partition sit back from the plank cut and retain contact with the baked ground. The scene checker slices the actual wall and boards at finished-floor height on both sides of the doorway and rejects exposed ground between them.

Choose a house in **Quarry hamlet**, then **Inspect house footprint** to see its fitted outline, the porch or workroom where present, and the walk from the road at a measured scale. These outlines reserve exterior space including projections and footings. The porch is an open work area.

![Fitted outlines and walks from the haul road for the longhouse and gabled house](house-footprints.jpg)

**Front entrance** controls the wall line under the main roof independently of its covering and the work porch. **From house family** gives the gabled house a recessed entrance and the cottage and longhouse flush entrances. Older graphs open with flush entrances. Choose **Recessed doorway** or **Flush with the façade** to apply that profile to every modular house.

![Gabled house from the lane, with a flush entrance and a one-metre recessed entrance](house-entrance.jpg)

Choose **House entrances** in the viewpoint menu to inspect the doorway at standing height. **Inspect house footprint** shows the entry recess in blue, the enclosed walls, the work porch where present and the walk from the haul road. In the mixed hamlet the gabled house's door moved 1.00 m back under the existing roof. The exported frame measures 1.20 m wide by 2.20 m high above the threshold, with 1.15 m minimum clearance beside the open leaf. The longhouse retained its previous GLB and placement.

**Interior floor** in **Plan the hamlet** selects **Earth** or **Timber planks**. New regional workflows use planks. Older workflows keep earth until edited. The Outpost planner fits the boards to the inside faces of the walls and follows the turn of a recessed doorway. R077 cuts the rendered terrain under the fitted floor and keeps the outdoor terrain in the entrance recess and work porch. At the floor edge, an 18 cm band of earth tapers to board height. Recessed entries use the kit’s corner post at each interior wall return. Select **House interiors** to see the floor area and look across the boards toward the doorway.

Set **House foundation** to **Stepped hillside stone** to fit an Outpost house to a bank. The fitter prefers suitable sloping lots, keeps each doorstep close to its walking surface and chooses among the published 0.5 m, 1.0 m and 1.5 m stone pieces. It measures the lowest surveyed ground over each footing’s complete projected footprint, so a dip between corners can require a deeper piece. The verifier checks actual contact against the exported terrain after the floor openings are cut. **Inspect house footprint** marks the deeper parts in purple. **Standard stone plinth** remains the default for earlier graphs.

The relief-2 hamlet with the garden and hay meadow fitted 48 footings, three of them 1.0 m deep at the gabled house’s downhill corner. Its standalone recipe replays the selected meshes without a terrain input. The two views use corresponding cameras relative to the house at the two fitted sites.

![The standard stone plinth and the stepped hillside footings on the same modular gabled house](stepped-foundations.jpg)

Turn on **Furnish the houses** in **Plan the hamlet** with **Timber planks** selected. The workflow rebuilds Greyhaven's carved bed, trestle table with crockery, chair and chest through Asset Tooling. The fitter uses the finished floor outline, the door's sweep, the window bays and the published models' measured footprints. It puts the bed and chest by walls and faces the chair toward the table, with a preference for window light. It reserves a 0.70 m route from the door to the room centre and checks access to each piece. [Greyhaven furniture producer](https://github.com/moritzbrantner/asset-tooling/pull/1093)

Change **Furniture seed** to rearrange the interiors independently of the house seed. Zero inherits the house seed, including in older workflows. The furnishing fitter reads the same floor, doors and windows for every furniture seed.

Enable **Fit a cooking hearth** on a furnished hamlet to build Greyhaven's arched stone firebox and hanging iron cauldron. The fitter puts the hearth against the interior wall beneath the chosen chimney, then arranges furniture around its measured footprint. The scene verifier checks the exported fire and flue anchors against the chimney's smoke anchor and measures access from the doorway. Choose **Cooking hearths** for a close-up or **Inspect house footprint** for its location. The offline district includes the hearth archive and producer recipe. Older workflows keep their existing furniture layout until the option is enabled. [Greyhaven hearth producer](https://github.com/moritzbrantner/asset-tooling/pull/1094)

With **Enclosed side workroom** and **Timber planks** selected, set **Side workroom use → Weaving room**. Asset Tooling rebuilds the warp-weighted loom and treadle spinning wheel. The fitter uses their measured footprints, leaves the loom clear of the window, and puts the wheel close to the light. It reserves a 0.70 m-wide walk from the passage to the room centre and both stations. **Furnish the houses** controls the main room independently. Select the room under **Side workrooms** to see the stations, or open **Inspect house footprint** for their positions. The standalone house recipes pin both assets. Earlier graphs use **Empty workroom**. The direct authoring option is `--workroom-use weaving`. [Greyhaven settlement prop recipes](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/settlement-props.md)

For a plank table, connect **Make a plank table** to **Cottage table recipe** on the furnished hamlet. Set its length, width, timber seed and optional woven runner. The table comes from Asset Tooling, and the fitter measures the resulting mesh before placing the furnishings. **Furniture seed** still controls placement. The checked 1.48 × 0.72 m table fits the gabled house and longhouse. Rebuilding the district from the earlier furnished run rebuilt one archive, the table, and reused the other eight. [Configurable Greyhaven furniture producer](https://github.com/moritzbrantner/asset-tooling/pull/1094)

![The original furnishing layout and furniture seed 37 from the same gabled-house camera](furniture-variation.jpg)

The verifier measures the actual exported meshes against the floor and tests access using an independent 5 cm walking grid. In the furnished stepped hamlet the eight new props fit the existing houses. The house locations, structural part transforms, floor geometry, routes, terrain and grass retained their previous results.

![The gabled room from the same camera before and after the cottage furniture fit](furnished-cottage.jpg)

Each furnished house's recipe pins the fitted pieces along with its structural modules. Completed runs expose the four furniture archives and their source recipes under **Generated assets**. To replay a furnished house on another workstation, extract each archive into `scenery/<asset-key>` beneath the public asset directory used by `r077_house_asset.py`, or point that command at the completed run's staged `assets/settlement-public`.

![Planks meeting the stone base of the timber post inside the gabled house; the covered approach beyond the sill stays earthen](house-interior.jpg)

**Build the viewer → Shingle variation** saves the timber tone range in the workflow. The default is 0.6. Use the slider in the house view to audition changes from 0 to 100%. The shader uses the published roof mask to identify whole shingles and continues their tone across adjoining bays. Slate keeps its released finish. Generic GLB viewers display the original material.

![Timber shingles with the published finish and with 60 percent tone variation on the same roof](shingle-variation.jpg)

In a fixed orthographic view of the longhouse at 140 pixels per metre, horizontal luminance correlation one tile apart fell from 1.000 to 0.831. Mean luminance changed by −0.13 on a 0–255 scale. Mean absolute change across the four bay joins was 2.88 levels, compared with 3.02 across interior tile boundaries. The zero-strength render matched the released finish pixel for pixel.

To rebuild one downloaded house, use its recipe and the fetched Outpost kit. The recipe records the local frame, entrances, part transforms and source digests. Positions are metres and yaw is radians. For a planked house, the Studio offline district includes the matching floor bundle in `assets/outpost-floor.kit/`. From the MMORPG checkout, set `district` to the extracted district directory and stage the two kits in a private directory.

```sh
public=$(mktemp -d)
mkdir -p "$public/buildings/outpost-floor.kit"
ln -s "$PWD/web/public/buildings/outpost.kit" "$public/buildings/outpost.kit"
tar -xf "$district/assets/outpost-floor.kit/outpost-floor.kit.tar" -C "$public/buildings/outpost-floor.kit"
uv run content/world/authoring/r077_house_asset.py "$district/house-01.recipe.json" \
  --public "$public" --asset-tooling ../asset-tooling --out artifacts/house-01.glb
```

An earth-floor house uses `--public web/public` directly. Choose a new output file for each edit. To regenerate the floor tile itself from the matching Asset Tooling checkout, run `bun scripts/build-outpost-floor.ts --out dist/outpost-floor`. The output includes its archive and source recipe. To verify the saved source recipe while rebuilding, add `--recipe "$district/assets/outpost-floor.kit/recipe.json"`.

**Grow broadleaf trees** feeds **Prepare assets**. The first bake runs Asset Tooling's growth, wood surface, foliage, detail levels and texture export. It grows three seasonal oaks and three seasonal beeches. **Include alders** adds three procedurally grown alders using the alder recipe. This requires the producer's Blender and KTX tools. The Studio keeps the producer's generation workspace under its output directory for subsequent bakes. The seed offset and branching angle multiplier apply relative to each species' recipe. For example, 0.9 takes the oak's 72° branch angle to 64.8°. Foliage and silhouette change with the resulting branch graph. [Asset Tooling tree producer](https://github.com/moritzbrantner/asset-tooling/blob/agent/published-scene-composition/docs/greyhaven-trees.md) · [Self-organizing tree growth research](https://algorithmicbotany.org/papers/selforg.sig2009.html)

Connect a **Shape a tree crown** node to **Oak crown** or **Beech crown** on **Grow broadleaf trees**. The crown node uses the same shift, width and start height as the Blender authoring graph. The producer fits each selected species' grown branches, then regenerates its wood, foliage and distance models. The workflow saves the crown choices with the generated kit's replay settings.

Connect **Shape leaf clusters** to **Oak foliage** or **Beech foliage** on the same growth node. Set cluster spread, spread variation, foliage density, leaf droop and droop variation independently of the crown envelope. Studio displays angles in degrees and writes the Blender producer settings in radians. A leaf cluster scales and tilts around its bud. Reducing density retains a stable subset of clusters, and baking refreshes the crown shade, distance meshes and the foliage bounds used by the regional fitter. Select the corresponding specimen under **Grown woodland** to inspect the result.

![The same oak seed with an authored branching angle and a narrower branching angle](oak-growth.jpg)

The district uses six seasonal oak and beech models at selected broadleaf locations. The inspector stand draws full-detail trees. Other grown placements use their first reduced-detail meshes. **Grown woodland** selects a specimen in the viewer. **Isolate selected asset** hides the surroundings so an artist can orbit the actual crown or inspect a house on its own. The displayed height, season count and leafy shoots come from the placed model and the producer descriptor.

In **Plan the woodland**, **Grown trees per occupied place** sets how many existing broadleaves to replace near the hamlet, kitchen garden and hay meadow. The supplied graph allows up to six per place. A saved graph that predates the control replays at zero. The actual count depends on available stems and clearance. Connect **Grow broadleaf trees** to **Prepare assets** to supply the models.

At the default meadow gate, a beech fits when its crown is rotated to the existing stem’s yaw. With the budget set to six, 13 of the district’s 14,280 tree models change. Some trees border two occupied places.

![Meadow gate before and after the woodland fit, from the same walking-height camera](settlement-trees.jpg)

The gate beech uses the producer’s reduced mesh and baked bark. In the earlier build, faces on the lower trunk sampled normals from other branches. After correcting the bark texture coordinates, the median agreement between the sampled normal and lower-trunk face normal rose from 0.35 to 0.93 on this mesh. The paired capture uses the same tree, light and camera in both builds.

![The lower trunk of the gate beech before and after fixing its bark texture coordinates](meadow-beech-bark.jpg)

To compare a budget of zero with an edited copy of the same graph, use the staged producer assets from the bake. The checker reads both GLBs, recovers planted stems from each source model's transform and checks retained models, replacement positions and the other district products.

```sh
uv run content/world/authoring/compare_r077_canopy.py "$baseline" "$candidate" --public "$public"
```

![The regional workflow and tree growth controls](growth-editor.jpg)

A successful Studio run provides the tree archive and the complete resolved species recipe. To replay that producer output from Asset Tooling, use the same Blender and KTX versions recorded with the bake.

```sh
bun scripts/build-greyhaven-trees.ts --simulated-only --include-piece alder --recipe recipe.json --out dist/replayed-woodland
```

Use the producer flags in the run receipt when replaying a different selection of broadleaves.

## Kitchen gardens

**Fit a kitchen garden** takes a hamlet plan and attaches a plot to a fitted house. **Bed pairs** selects one, two or three pairs of the released Greyhaven cabbage and carrot bed. Set it to zero or connect the hamlet straight to the dressing stage to omit the plot. The generator fits a break in the rail fence to the approach, leaves working space between the beds, and keeps the household path connected to the existing road. Studio rebuilds the bed with Asset Tooling. **Crop seed** changes the leaf shapes and plant sizes while the timber frame and fitted plot stay in place. The archive and recipe are downloadable from each run. Crop growth and harvesting belong to the game.

![The kitchen garden viewed from its gate with the longhouse behind it](kitchen-garden.jpg)

The default four-bed plot occupies 29.45 m² and has 1.83 m of measured gate clearance. Choose **Vegetable beds** or **Garden gate** to inspect the site or walk there from the road. **Cabbage and carrot foliage** looks across a planted bed from the central aisle at player eye height. Spacing the beds around a working path gives access to the plants without crossing the planted soil. [Raised bed layout guidance](https://extension.umn.edu/garden-and-home/yard-and-garden/gardening-in-minnesota/raised-bed-gardens)

The shared workbench is in [Procgen Studio](https://github.com/moritzbrantner/procgen-studio). This repository owns the R077 node catalog, execution adapter, regional viewer and release checks. From the Studio checkout, launch the adapter with `bun src/cli.mjs studio --project ../mmorpg/web/scripts/r077-workflow/project.mjs`, adding the checkout and output flags below as needed. The game-local command also accepts `--procgen-studio DIR` or `PROCGEN_STUDIO_ROOT` for a non-sibling installation.

## Hay meadow

**Fit a hay meadow** adds a fenced field with a cart track off the haul road. **Meadow size scale** changes the area before the field is fitted. **Haystacks** sets the number of stacks; each uses the independently buildable settlement haystack prop. **Mown area** sets the target width of the mown bands as a percentage of the band spacing. Zero leaves the field standing and 100 cuts the field. Sloped sites follow a height field; near-level sites use the field frame. Short and dry grass represent cut growth, and tall and clumped grass form the standing bands. Regional grass density and patch scale apply to the meadow.

In the viewer select **Mown swaths** or **Cart entrance**. **Copy camera link** saves the orbit and target in the URL. Open the same fragment on a second exported region to compare the same patch of ground, including when its meadow is disabled. The grass renders in the viewer using the production foliage field.

## Woodland shrubs

**Grow woodland shrubs** connects Asset Tooling’s woodland bush kit to **Prepare assets**. The seed varies the shape of the two individuals for each of the six species. **Spread multiplier** changes crown width and depth at the producer while retaining each species’ authored height. **Plan the woodland** controls how many bushes the region can place. Disconnect the growth node to use Greyhaven's original nature-kit shrubs.

The region chooses among hazel, holly, hawthorn, elder, bramble and juniper using slope, relative rainfall, woodland cover and nearby canopy stems. It tries small pockets around margin anchors and fits each crown against neighbours, trails, water and working areas. A comparison at a budget of 160 reduced the median distance to the nearest shrub from 42.83 m to 4.84 m. Terrain, paths, houses and grass retained their previous hashes. These habitat weights are regional art direction.

**Streamside shrub share (%)** on **Plan the woodland** uses part of the existing shrub budget to fit pockets beside the alders. Connect **Grow woodland shrubs** and enable **Streamside alder cover (%)** to supply both populations. A streamside shrub must stand on dry ground within 16 m of surveyed water and 12 m of its fitted alder. The streamside mix favours elder, bramble, hazel and hawthorn. Crown clearance and the available openings determine the final count. Any unfilled share stays inland. Each pocket draws from its own alder's seed, so gaining or losing one alder leaves the other pockets in place. The stock graph uses 40%, and older graphs use 0%. The direct authoring option is `--streamside-shrub-share 0–100`. [Forest Research riparian woodland guide](https://www.forestresearch.gov.uk/publications/managing-riparian-woodland/)

Choose **Streamside understory** to inspect a fitted group at the bank. The regional checker matches each reported bank shrub to its exported placement, checks its distance to the exported water and associates it with a verified alder. At 40% of a 160-shrub budget, the furnished relief-2 district fitted 39 shrubs in 13 alder pockets. The rest of the budget fit elsewhere in the woodland.

![A four-shrub pocket on the hillside and one flowering hawthorn from the same regional build](shrub-pockets.jpg)

In the viewer, choose **Woodland patches** to orbit a group or **Woodland shrubs** for an individual. The camera tests sightlines through nearby geometry. **Isolate selected asset** shows the individual on its own. Each completed Studio run lets you download the verified offline district, or expand **Generated assets** to get individual kits and recipes. To replay a shrub kit with the same Asset Tooling revision and toolchain, run:

```sh
bun scripts/build-woodland-bushes.ts --recipe woodland-bushes.kit.recipe.json --out dist/replayed-shrubs
```

## Edit and regenerate r077

The regional workflow opens in the shared Workflow Editor. The default graph connects two editable numbers and the tree, shrub, hamlet, woodland and grass operators to five required build stages. Survey terrain generates the 5 m surface. Prepare assets reads the fetched releases or runs the Greyhaven producers. Dress the district consumes both results. Verify the district checks the exported geometry and its source assets before Build the viewer publishes the scene.

Place the MMORPG, Asset Tooling, Workflow Editor and Workflow Runner checkouts alongside each other. Use the Asset Tooling version from [the companion PR](https://github.com/moritzbrantner/asset-tooling/pull/1090). Use the repository’s Rust toolchain for blade coverage projection and the browser species definitions. From the MMORPG repository, prepare the dependencies and start the local studio.

```sh
scripts/fetch-bundles.sh
bun install --cwd web --frozen-lockfile
(cd web && bun run build:wasm)
(cd ../asset-tooling && bun install --frozen-lockfile)
(cd ../workflow-editor && bun install --frozen-lockfile && bun run build && bun run example:build)
(cd ../workflow-runner && bun install --frozen-lockfile && bun run build)
bun web/scripts/r077-workflow/cli.mjs studio
```

Open the printed local address. Select **Relief amplitude** or **Meadow budget**, edit **Value** in the inspector and choose **Bake district**. A connected number supplies the corresponding stage input. Disconnect it to use the setting on the stage itself. Survey terrain also exposes the workings seed. Dress the district exposes the vegetation seed. Choose **Save workflow** to keep your graph, including its wiring. **Open workflow** restores it.

Set **Relief amplitude** to 2 for steeper ridges and deeper valleys with the same seeds. Survey terrain reshapes the surrounding slopes while holding the surveyed road, bank and border elevations. The dressing stage fits the hamlet, woodland, kitchen garden and hay meadow against the rebuilt terrain before the region verifier runs.

Set **Quarry cut depth (m)** on **Survey terrain** to carve the working floor and upper bench directly into the 5 m terrain behind each surveyed quarry mouth. The grade profile blends out at the sides and natural rim, and the cut is capped at the requested depth. The sloped faces use the published rock scan, with fitted limestone fragments at the bench feet. The setting ranges from 0 to 6 m. A paired 6 m bake measured maximum cuts of 5.40 m and 5.73 m at the two sites. The haul tracks, district layout and modular house exports matched, and changes to grass coverage stayed within the quarry vicinities. [Quarry bench terminology](https://courses.ems.psu.edu/mng230/node/877)

**Water bed depth (m)** on **Survey terrain** sets the maximum depth of the review gravel bed, from 0 to 3 m. The water mesh uses the surveyed elevations and footprint. The bed meets the dry ground at the survey seam, then deepens over the first 6 m using distance to the bank. The profile continues through open atlas borders. An overlay uses the published mud scan to darken nearby dry ground. Render Engine’s water material shows the gravel through the shallows in the outdoor lighting pass. The stock graph uses 2.4 m, and earlier graphs use 0. The game terrain and water volumes come from their authoritative sources.

**Shoreline trim (m)** on **Survey terrain** rounds the square corners that the atlas grid leaves in the surveyed shoreline. Each corner becomes a quadratic curve that meets both straight banks tangentially. The trim sets the maximum length cut from each bank, from 0 to 10 m. The curve moves the bank by at most trim ÷ 2√2. Corners within 5 m of the region border keep their surveyed position, so both water crossings into the neighbouring regions stay exact. An inside bend stays square where its curve would come within 0.5 m of a fitted track. The terrain mesh splits its triangles along the fitted bank, and the water, gravel bed and dry ground share every seam vertex. Alders, streamside shrubs, tree crowns, the hamlet, garden and meadow keep clear of the fitted water. The stock graph uses 10 m, which rounds seven corners and moves the bank by at most 3.54 m. Earlier graphs use 0 and keep the surveyed cells. The direct authoring option is `--shoreline-trim 0–10`.

The [Wooded ridges workflow](wooded-ridges.workflow.json) combines relief 2 with 32 detailed conifers. In this build, the 90th-percentile dry slope increased from 20.65° to 30.22°. Dry terrain at or above 25° covered 0.254 km², up from 0.047 km². The fitter moved the hamlet to a site that can hold both houses, four planted beds and the three-stack meadow. The paired views use the same camera positions.

The furnished workflow also replays at both relief settings with the same seeds and asset recipes. In a one-parameter comparison the surveyed tracks and district layout exports were byte-identical. The higher relief moved the fitted hamlet about 97 m and changed the exported woodland and grass coverage. Both runs passed district verification.

![R077 relief 1 and relief 2 from matched town and woodland cameras](stronger-relief.jpg)

![The editable regional graph with separate hamlet and woodland inputs](workflow.jpg)

Select **Plan the hamlet** to set the number of houses (0–3) and independently include fenced yards, a lookout tower and an enclosed working hut. **Plan the woodland** controls canopy density (0–150%) and up to 400 additional shrubs. At 100% the original trees occupy the site outside the new plots. Higher densities fill suitable openings with younger trees. The two plans connect to separate inputs on **Dress the district**. Disconnect a plan to restore that layer’s original regional settings. The default example adds two houses, the hut and tower, fenced yards and 160 shrubs.

The fitter searches actual haul-road stations for a dry site with enough room for the selected structures, their entrances and a connected spur. It also checks the requested garden and meadow before choosing the site. If a plot cannot fit, it tries the next ranked hamlet with the same requested buildings and access criteria. The houses and hut use the game’s Outpost modules. The lookout uses the released Fortress corner tower. The fence segments follow the height and direction between adjacent ground samples. In the viewer, choose a building under **Quarry hamlet**, then **Walk from the haul road** to follow its generated approach. The tower tour reaches its base.

Choose **Grass verge** in the regional viewer to inspect the blades up close. The viewer uses the game's GrassField renderer, Greyhaven's four blade species and its wind response. The region GLB carries the terrain, trees, shrubs and optional flowers. Open `explore.html` to see the animated blades generated from `grass-field.json`. [Greyhaven foliage decision](https://github.com/moenarch-games/mmorpg/issues/1760)

**Plan the grass** controls the habitat mix, field density, patch scale and flowering. The default chooses short, tall, clumping and dry-site blades by habitat. Pick a single species to compare it at the same camera station. Reducing density thins the source population. Increasing it fills sparse pockets up to the meadow budget. A density of zero clears both blades and flowers. The checker reads the exported blade coverage, terrain heights, neighbouring tile edges, flower footprints and published model identities.

Set **Woodland grass cover** on **Plan the grass** to grow irregular drifts outside the haul tracks and cave trails. The control ranges from 0 to 100 and defaults to 0 in existing workflows. The sampler uses fitted slope, crown exposure, local rainfall and atlas cover to choose among the same Greyhaven blades. It keeps populated cells within 30 m of those routes and screens all four terrain triangles in each cell. The existing meadow and verge populations keep their own budgets and placement rules.

**Hillside grass cover** grows separate glades beyond the 30 m route corridor. It looks for openings between trees, excludes steep terrain and protected features, and chooses the same Greyhaven blade species by moisture and exposure. It evaluates canopy exposure again at individual roots to resolve edges within a terrain cell. The fitted source population also paints the published grass material beneath the glades for distant views. Set it to zero to disable the glade layer.

Both controls use ellipses fitted to the horizontal foliage bounds of the placed trees. A saved Blender crown treatment can change those bounds and move the grass drifts when the district is regenerated. Each tree uses its published leafy LOD1 as the habitat reference, so changing only the displayed LOD keeps its shade estimate stable. Overlapping crowns attenuate the vertical exposure together. This is a geometric habitat proxy with a fixed attenuation coefficient. [Ellipsoidal crown models in canopy research](https://gmd.copernicus.org/articles/13/4789/2020/index.html)

The view below compares 0 and 100 using the [Wooded ridges with forest floor workflow](woodland-floor.workflow.json). The terrain, trail, buildings, canopy and fern kit are the same in both runs. Comparing exported coverage at the same world coordinates found increases at 126,845 half-metre samples, of which 33,436 lie on slopes above the original 13.5° verge limit. The comparison found no increase inside the baked haul-track mesh.

![The same woodland track with woodland grass cover at zero on the left and 100 on the right](woodland-slopes.jpg)

![Procedural foliage at the r077 grass verge](foliage.jpg)

In the default two-house hamlet the bake produced 2,978 grass source patches across 674 tiles, plus 197 flowers. At Medium detail the renderer reported 11,468 blades at **Grass verge** and 1,520 at **Woodland track** after streaming settled. These are counts at those camera positions on the RTX 3060 Ti.

**Plan the woodland** adjusts conifer share and fern density. Wet woodland, managed coppice and old-growth retain their own species rules. Use the **Woodland track** viewpoint to compare these settings.

**Streamside alder cover (%)** selects a share of the existing wet-woodland stems within 32 m of surveyed water. The fitter starts on suitable banks and tests each leafy tree mesh against the channel, tracks and occupied ground. Retained trees keep their original roots and orientation. The region uses the actual alders to estimate canopy shade for grass and ground cover. The stock graph includes the alder producer and fits every eligible bank stem. Older workflows use 0%. Select **Streamside alders** in the regional viewer to inspect a group. [Alder habitat and tolerances](https://www.forestresearch.gov.uk/tools-and-resources/tree-species-database/common-or-black-alder-car/)

**Woodland stand variation (%)** groups ordinary mixed woodland into taller stands, shorter regrowth and openings. A seeded field varies the size of whole groups, with a second field opening smaller gaps. Steeper ground holds fewer stems inside those openings. Retained stems keep their position, orientation and source model. Old growth, coppice, wet woodland, and trees selected for close inspection or around occupied plots keep their original transforms. The fitted canopy feeds the forest-floor and grass stages. The stock graph uses 100. Earlier graphs and unwired woodland plans use 0. This is a geometric model of stand structure, informed by observed canopy gaps and regeneration in European beech forests. [Field study](https://pmc.ncbi.nlm.nih.gov/articles/PMC3538742/)

To compare two bakes with the same seeds and settings, save the graph at 0 and 100. The comparison uses the exported GLB instance transforms and verifies neighbouring tree sizes, retained landmarks and the terrain, track and house hashes.

```sh
uv run content/world/authoring/compare_r077_stands.py "$baseline" "$candidate" --public "$candidate/assets/public"
```

The furnished relief-2 comparison cleared 1,409 stems and retained 12,443. Of the retained trees, 5,962 were at least 10% smaller. The mean difference in relative height change was 5.3 percentage points for tree pairs within 25 m and 18.3 points at 75–150 m. The checker matched all 1,000 protected stems in both exports. **Woodland track** displays the resulting tree and forest-floor populations.

**Detailed conifers near routes** upgrades up to 64 existing mixed-woodland stems with Asset Tooling's grown Scots pines, windswept pines or spruces. It chooses the family by slope, exposure and moisture, then fits the measured crown around paths, working clearings and the meadow. A value of 0 retains the original palette. Try 32 to review the different silhouettes in a single district. [Greyhaven pines and spruces](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/greyhaven-pines.md)

**Detailed broadleaves near routes** uses the connected **Grow broadleaf trees** kit to upgrade up to 192 existing broadleaf stems near tracks and walks. It keeps existing stem positions and spreads the replacements across route sectors, with a minimum 7 m between upgraded trees. Drier, exposed ground favours oak and sheltered, moist ground favours beech. A value of 0 uses the original route trees. The furnished relief-2 run upgraded 128 stems with the saved kit. The independent checker measures distance to the exported paths and checks baked crown clearance.

**Grown woodland cover (%)** extends the same oak and beech kit to existing ordinary broadleaf stems across the district. Increasing cover retains the previous choices and tries more stems. The placement preserves the stem, yaw, and horizontal scale. A larger crown must clear tracks, water, works, occupied plots and the region boundary. The fitter prefers beech in moist, sheltered woodland and oak on drier or more exposed sites, then tries another individual if its preferred crown does not fit. This setting applies to ordinary mixed woodland. The foliage meshes are used within 70 m of the surveyed routes, with simplified grown crowns beyond that distance. The run receipt counts each mesh level, and the checker measures the baked crowns and exported paths independently. [European Atlas of Forest Tree Species](https://forest.jrc.ec.europa.eu/media/atlas/Fagus_sylvatica.pdf)

At 100% in the furnished relief-2 candidate, 7,613 of the 9,558 ordinary broadleaf stems upgraded. The solver assigned 1,229 to the foliage mesh and 6,384 to the distant crown. Counting every exported tree instance before culling gave 13.64 million triangles, down from 15.13 million. All 13,852 stem placements, terrain, roads and houses were verified against the previous build. Grass placement follows the new crown geometry.

**Leafy old-growth reach (m)** applies to the distinct ancient oaks and beeches already in the scene. The setting controls how far from the surveyed routes the bake can use the published leafy mesh. The wider model must fit its existing stem, scale and orientation while clearing the paths, buildings, workings, water, meadow and region border. Zero keeps the coarse crowns. The range is 0–1,000 m, so a nearby route review can keep a narrow reach and an aerial review can include the western ridge.

On **Prepare assets**, set **Ancient trees and forest floor** to **Rebuild in Blender** to generate the old-growth kit through Asset Tooling. The run carries the rebuilt archive and its Blender source lineage. Use **Leafy old-growth reach (m)** to control where the leafy meshes appear. The revised Asset Tooling recipe builds those meshes with layered leaf clusters. [Layered old-growth crowns](https://github.com/moritzbrantner/asset-tooling/pull/1097)

On the furnished relief-2 workflow, a 220 m reach upgrades 91 old-growth trees and an 800 m reach upgrades 182 of 191. The 800 m export retains all 13,851 stem transforms and the same terrain, route, grass and house files. The instanced canopy triangle count before culling rises by 3.2%. [Published old-growth assets](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/greyhaven-old-growth.md)

**Forest-floor patch budget** replaces the legacy ferns with habitat-dependent groups of ferns, bracken, bluebells, wood anemones, mushrooms and leaf litter from Asset Tooling's Greyhaven kit. The fitter uses existing tree stems, slope, rainfall and distance from trails. It keeps whole patches out of the tracks, the meadow and nearby works, and tilts leaf litter to the ground. A value of 0 uses **Fern density**. The [Wooded ridges with forest floor workflow](woodland-floor.workflow.json) places 1,200 patches alongside tracks on the relief-2 terrain. [Greyhaven forest-floor producer](https://github.com/moritzbrantner/asset-tooling/blob/main/docs/greyhaven-forest-floor.md)

The fitter alternates between 32 m route sectors as it spends the forest-floor budget. In the furnished relief-2 district, the same 1,200 instances reached 114 sectors, up from 111. The busiest sector fell from 36 to 33 instances. This comparison assigns every plant to the nearest point on the exported trail network.

![A matched woodland view with legacy ferns on the left and the published forest-floor kit on the right](forest-floor.jpg)

Stage the optional conifer and forest-floor kits in the chosen public asset directory before baking a workflow that uses them. With the default public directory:

```sh
bundle_dir="$(mktemp -d)"
for release in greyhaven-pines greyhaven-forest-floor; do
  archive="$release.kit.tar"
  gh release download "$release" --repo moritzbrantner/asset-tooling \
    --pattern "$archive" --pattern "$archive.sha256" --dir "$bundle_dir"
  (cd "$bundle_dir" && sha256sum --check "$archive.sha256") || break
  dest="web/public/scenery/$release.kit"
  mkdir -p "$dest"
  tar -xf "$bundle_dir/$archive" -C "$dest"
done
```

**Prepare assets** can rebuild the forest material from its Asset Tooling recipe. The local studio makes that producer's archive and recipe available for download. Saved workflows from the earlier grass-card preview migrate when opened. [Terrain producer](https://github.com/moritzbrantner/asset-tooling/blob/agent/published-scene-composition/docs/greyhaven-terrain.md)

Each successful run has its own directory under `artifacts/r077-studio/runs`. Open **Open regional viewer** for the scene or **Open run receipt** for resolved parameters, repository revisions, timings, kit and artifact digests, and the independent district checks. The viewer’s **Edit generation workflow** link returns to the graph used to build it. Copied together, `explore.html` and `workflow.html` also work offline. The offline editor saves graphs for a workstation with the generator installed.

Replay a saved graph headlessly with the same compiler, runner and producers. Use `--asset-tooling`, `--workflow-editor` and `--workflow-runner` when the checkouts have other locations.

```sh
bun web/scripts/r077-workflow/cli.mjs bake --workflow r077.workflow.json
```

For an authoring edit, use `--reuse-assets-from` with a completed run ID in the same output directory. The earlier run serves as the source for matching generated kits and props. The bake compares effective growth settings and recipe parameters, verifies the saved archives and stages them anew. A changed crop seed rebuilds its vegetable bed. The survey, placement, independent district check and viewer export run with the new workflow. The new offline package includes the reused archives and their recipes. Omit the option for a fresh Asset Tooling build.

```sh
bun web/scripts/r077-workflow/cli.mjs bake --out artifacts/r077-studio \
  --workflow edited.workflow.json --reuse-assets-from "$run_id"
```

The checked R077 run with furniture seed 37 reused nine archives. Seven furniture transforms changed. The terrain, tracks, grass, building positions, and structural parts matched the original furnished run. The two observed bake times on the authoring workstation were 4m 36s with asset builders and 1m 14s with saved assets. Replaying that run with crop seed 81 rebuilt the vegetable bed and reused the other eight archives.

![An enclosed working hut and the quarry lookout in the baked three-house variant](hamlet.jpg)

Three checked workflow runs illustrate the independent controls. All three kept byte-identical terrain, tracks and town layout.

| Workflow | Houses / huts / towers | Fence sections | Canopy trees | Additional shrubs |
| --- | ---: | ---: | ---: | ---: |
| Forester’s house, 45% canopy | 1 / 0 / 0 | 0 | 6,433 | 30 |
| Default roadside hamlet, 100% canopy | 2 / 1 / 1 | 28 | 14,287 | 160 |
| Larger hamlet and grove, 125% canopy | 3 / 1 / 1 | 42 | 17,858 | 300 |

Each walk ends at its own lot. The independent geometry checks found a maximum approach grade of 3.81% in the larger hamlet and counted 73 source model and material entries. The hut and houses have working-model doorway anchors. The viewer supports exterior inspection and the approach walks.

## Explore the outdoor beta

Run from the MMORPG repository with an Asset Tooling checkout alongside it. The composer comes from [Asset Tooling #1090](https://github.com/moritzbrantner/asset-tooling/pull/1090). The game’s bundle fetcher retrieves the published models and matching animation libraries.

```sh
scripts/fetch-bundles.sh
bun install --cwd ../asset-tooling --frozen-lockfile
uv run --locked content/world/authoring/atlas.py r077-candidate --public web/public --asset-tooling ../asset-tooling --hamlet-size 2 --shrub-budget 160
bun install --cwd web --frozen-lockfile
(cd web && bun run build:wasm)
bun web/scripts/r077-review/build.ts artifacts/world-atlas/r077
uv run content/world/authoring/check_r077_district.py artifacts/world-atlas/r077 --public web/public
```

Open `artifacts/world-atlas/r077/explore.html` directly. You arrive at eye height on the street facing the square. Select **Town overview** to see how its seven buildings fit the site.

- Pick a resident by name or click their figure. Each walks between a distinct door and the square and stops for conversation. Ask Dara, the steward, for the cave survey.
- Choose **Walk from town to the cave** to follow the connected streets and haul road. Walk at 1.5 m/s, step three metres with the arrow controls, or drag the distance slider to inspect any stretch of ground. For a shorter visit, choose **Cave mouth** and **Enter the cave**. Record the passage headroom from inside the chamber and deliver the field note to Dara. The survey lasts for the current review session.
- Select **Hill summit** and **Climb from the trail fork** to follow the surface route above the cave.
- Choose **Inspect published assets** to see a model or material’s release path, placement or binding count, source digest and referenced files.
- Open the regional map to find the town, summit and cave in relation to both border approaches. **Spline detail** opens the bend with the largest measured departure from the grid route.

The page embeds the GLB, maps, locomotion clips and texture decoder. Open it directly without a server. The standalone GLB retains its skinned figures, textured models and instanced trees. Walking and conversations run in the regional viewer.

## Published models in this district

| In the region | Existing asset or assembly |
| --- | --- |
| Four homes, forge and storehouse | The game’s house, farmhouse and smithy layouts from `content/greyhaven/authoring/outpost-buildings.json`, assembled with published Outpost walls, doors, roofs and fittings |
| Quarry hamlet | Parameterized Outpost timber houses, a small enclosed workshop, a Fortress corner tower, and fitted Settlement Props fence sections |
| Town hall | Greyhaven inn shell, roof, ceiling, furniture and door fitted to the hall lot |
| Seven residents | Three dressed Ranger variants from the male and female releases, with their matching idle and walk clips |
| Woodland | Greyhaven Nature broadleaf and conifer trees, including the foliage-card variants in the distance, old-growth oak and beech, and two fern species from the old-growth release. |
| Meadows and verges | The Outpost meadow sampler supplies habitat locations for procedural Greyhaven blades and the optional published flowers. Their footprints clear the roads, buildings, water and working floors. |
| Ground and roads | Greyhaven Terrain supplies forest floor, coppice grass, quarry gravel, wet mud and path scans. Both charcoal sites use the darkened mud scan. Each layer retains its published repeat scale. |
| Cave | A tunnel, a small chamber and three end caps from the Limestone Caves kit, aligned at the published openings under the regional hill |
| Working and survey equipment | Settlement Props and Limestone Rocks supply timber stacks, an awning, posts, the lantern, stone blocks, scree and cairn stones |

MMORPG owns the terrain, route network, placement, dialogue and survey. Asset Tooling supplies the model geometry, rigs, materials and textures. In the exported GLB each model placement carries its source path in `extras.publishedScene`. In `candidate.json`, `scene.greyhavenKit.assets` records the source scene hash, resource hashes and instance count for every selected entry. The hall and resident outfits are casting choices for this candidate.

![Cora outside the forge in the published work outfit](smith.jpg)

![The limestone chamber and survey lantern](chamber.jpg)

![The grass-topped hillside and the walking trail above the cave](summit.jpg)

![Limestone beds along the excavated slope and gravel floor](quarry.jpg)

![Charcoal working with kiln mounds, timber shelter and stacks](charcoal.jpg)

[View the regional map](map.png).

![A grid-routed bend and its fitted haul track](track-fit.png)

## How the ground determines the works

The generator samples the shared atlas polygon and bilinearly interpolates the continent's 40 m elevation lattice to a 10 m layout lattice. Routes, buildings and cave modules are fitted on this surface. A nested 5 m surface then strengthens existing ridges and drainage hollows. The bedding follows the hillside elevation. Relief fades to the original surface at roads, doorways, the cave, water and regional borders. The regional polygon covers 1.345 km². Its underlying atlas rises from 275 to 383 m.

Away from paths, the renderer samples the released scans using the hexagonal tiling implementation already used by the game. Terrain, haul shoulders and verges share world coordinates, so the pattern stays in place as the camera moves. The terrain descriptor controls rotation, scale and variation. Smooth habitat weights and the heights encoded in each scan soften material boundaries. The viewer streams nearby grass tiles as the camera moves. Its grass readout reports the renderer’s live workload.

A controlled 36 m render of the 3 m forest-floor scan measured greyscale correlation at exactly one tile spacing. It was 1.000 in both directions with plain tiling and 0.018 east and 0.005 south with hex sampling. Mean greyscale changed from 102.53 to 103.39 on a 0–255 scale. This measures exact repetition in that material and view. Standalone GLB viewers use standard glTF shading and can show the original repeat.

Quarries require dry ground and a measurable rise behind the track approach for a working face. Charcoal sites need gentler grades and nearby dry woodland for coppicing. An eight-neighbour least-cost search penalizes wet ground, slope and elevation change and rejects steps above an 18% grade. The grid route guides a cubic Hermite spline with shared tangents. The fit keeps working entrances, junctions and portal endpoints fixed. It adds control points where the wide bends would enter water, leave the region or exceed the sustained grade limit. The map, exported track mesh, vegetation clearance and camera tour all use the same spline samples, at most one metre apart. The site floors blend back into the hillside. Released limestone ledges and outcrops overlap along the curved uphill edges of both quarries. Each cart sits clear of the haul track. A separate verifier reads the finished track graph, checks both border approaches, containment and water avoidance, and measures the grade again after cutting the working floors.

Town placement rotates the seven lots against surveyed haul-track vertices and screens them for dry land, footprint separation, foundation relief and street grade. The cave search reserves dry ground for the hill, the published cave modules and the walk from the road. It cuts the regional terrain along the actual cave floor footprint so the two surfaces do not block one another. The hill carries forest floor near its foot and grass on its gentler crest. Sampling by projected triangle area anchors four limestone outcrops on the exposed flanks and 19 bushes on gentler surfaces, accounting for each asset’s clearance from the climbing trail. The cave approach and the summit trail carry the released path material. The summit trail uses the haul roads’ cubic Hermite sampler, follows the finished hill triangles and stays within the dry corridor. At half-metre sampling or finer, its sharpest heading change is 9.1°. Its entrance connects to an exact track station. Routing uses three-dimensional vertices, so a path over the tunnel roof does not create a shortcut into the chamber.

**Plan the grass → Woodland ground blend (%)** controls how much the ground responds to the fitted woodland. The same measured foliage crowns that guide blade placement shade the forest-floor scan. Rainfall and wet woodland shift the soil toward cooler tones. Gentle, open patches receive the published grass scan, with patch edges drawn from the vegetation seed. The grass skin fades at paths and clearings and excludes any triangle that overlaps a fitted route or lot. The meadow retains its mown and standing bands. Change **Grass density** independently to adjust the actual blades. New workflows start at 100. Earlier graphs keep their original ground at 0. The direct authoring option is `--ground-ecology 0–100`.

The example uses work-placement seed 77 and scenery seed 733177. Use `--seed` and `--vegetation-seed` to change those layers independently. They are separate from the atlas spatial anchor at (−1000, 900) m.

## Original district measurements

These measurements describe the original district before the optional hamlet and woodland operators.

| Measurement | Result |
| --- | ---: |
| Homes, workplaces and hall | 7 |
| Residents with door-to-square routes | 7 |
| Square to chamber along the exported network | 187.2 m |
| Published entrance width / chamber module width | 4.00 m / 12.50 m |
| Maximum sampled summit trail grade | 37.32% |
| Shared atlas polygon area, measured with GEOS | 1,345,010 m² |
| Unique haul track | 2,818.8 m |
| Steepest 10 m run along the final centreline | 18.93% |
| Steepest local segment between adjacent spline samples | 24.26% |
| Ground-height samples changed to form working floors | 70 |
| Dry terrain raised or lowered by over 1 m | 768,975 m² |
| Maximum local lowering / raising | 16.10 m / 13.94 m |
| 90th-percentile dry slope, before / after | 13.20° / 20.65° |
| 90th-percentile slope 18–80 m from town, before / after | 6.45° / 12.31° |
| Maximum height change at sampled walking surfaces | 0.000 m |
| Canopy trees, including 85 old-growth beech and 110 old-growth oak | 14,296 |
| Understory fern patches | 614 |
| Meadow patches | 3,200 |
| Rocks and bushes scattered at the quarry edges | 78 |

The terrain mesh is clipped to the actual atlas polygon and preserves the atlas water boundary. Two bakes produced the same artifact hashes. All five centrelines are simple and meet only at declared junctions. GEOS checked the four working footprints against the atlas polygon. A separate read of the exported GLB found zero road surface outside the region or overlapping water. Across the branches, the 95th-percentile angle between consecutive 5 m chords fell from 23.8° to 5.6° when sampled every half metre. Khronos glTF Validator reported zero errors. Its 198 warnings cover KTX2 MIME and image decoding support, generated tangents, and skinned meshes below placement nodes. The offline browser loaded the instancing extension and exercised working selection, regional map and track tour. These checks cover geometric consistency. In-game traversal, harvesting, player collision and cross-zone handoff remain open.

With `--public`, the checker compares each selected model’s drawn primitive counts, skin joint counts, material texture bindings and embedded images against the release. It also compares vertex positions and indices for the uncompressed sources. It checks 63 published model entries, 5 terrain material entries and 62 embedded images. For the ground materials it also compares sampler settings, world-space UVs, the release texture repeat, stochastic settings and descriptor digest. Changing one byte of an embedded limestone texture caused this comparison to reject the export. The district checker reads the exported JSON and GLB independently. It reconstructs the road graph, checks shortest distance with FIFO label correction, projects building meshes into the region and shoots vertical rays through the finished surfaces. The walk samples have supporting geometry within 0.11 m. The fitted doorways retain an unobstructed approach across a 0.70 m body band. The cave centreline samples show 3.24 m minimum headroom, and all seven projected building footprints are disjoint, dry and inside the region.

`district.json` contains buildings, street geometry, resident identities and routes, cave geometry controls, climb samples and the square-to-chamber itinerary. The chamber floor includes a short section at a 51.74% sampled grade. The closed building doors are destinations for residents. The cave can be entered. Building interactions and authoritative multi-level collision remain game integration work.

`candidate.json` records atlas and kit identities, seeds, site coordinates, border approaches, metrics and SHA-256 digests. `terrain.json` contains the graded rectangular heightfield with explicit triangle corner heights and the region rings in atlas centimetres. Its rectangular halo supports interpolation at the boundary. `tracks.json` records the centreline samples in world metres with Y up. The review camera uses those heights. The live game continues to use its accepted zone content.
