# Greyhaven's Waterworn Gorge

## The Greywater through Greyhaven Outpost (#1301)

The Greywater flows into Stillwater from the northwest. The lake's rim outlet follows the
west side of Redbrand Hollow to the cascade. Below the fall, the river enters the Outpost
through the mill's wheel bay. It bends past the market footbridge and the washer's bank,
exits beneath the southern palisade and disappears into the limestone sink. The regional
Greywater rises below the south rim and continues past the hamlets.

The river runs over pale gravel shallows and scours deeper pools inside the west palisade
and downstream of the culvert. The mill, bridge and culvert constrict the river. Mill Bank
Walk leads from the stone mill passage along the north bank to the first pool. Broken
clusters of stones and reeds leave the banks open, while foam marks the cascade, mill and
riffle. The upper watercourse joins Stillwater's calm surface at its existing shoreline.
The Millbrook sluice retains a narrow run beneath its stone stop and a dry bank for its
lever. The lower market stalls and goods sit on dry ground below the keep, off the
Marshal's route. The tanner's racks, tailor's loom and riverfront lamp stand above
the new waterline.

`content/greyhaven/landscape.json` gives the lower course a half-width and centre depth
at each control point, in centimetres. Core interpolates them along the channel and carves
the 4 m collision terrain. That terrain determines the water's actual depth and banks within
the existing downstream current volume. Both clients use the same rendered terrain and water
material. Their local maps trace the same water ribbons and cascade. The Outpost gates,
market bridge, lake ford, mill and regional trade routes retain their established alignments.

![The Greywater bends past the western mill inside Greyhaven Outpost](images/greywater-outpost.jpg)

![Stillwater's outlet at the lake's woodland shore](images/greywater-stillwater-outlet.jpg)

The native views use the game's default daylight. The Outpost view looks from
`[-7.5, 13, 44]` m toward `[-19.5, 2.1, 24]` m. The lake view looks from
`[-64, 13.8, -28]` m toward `[-73, 11.4, -40]` m.

In Chromium WebGL2, movement commands took a player from the regular Outpost spawn across
the market footbridge and back, onto the pool bank via Mill Bank Walk, and outside the
palisade through the mill's stone passage. The player reached the west bank without jumping
or teleporting.

Shared conventions revision `d3f519264c4de4f086d19a1c704de47fba37c5a4`.

## Review version

The playable brook, bridge and western slopes now combine short clustered turf,
low authored terrain rises, soil/gravel breakup, worn cart tracks, fractured rock
spurs and talus, shallow translucent water and local flowing foam. The western
water opening is a mill with a supported bank crossing and sloped approaches.
Both clients share the presentation; native and browser water suppress their own
opaque shadow silhouettes. The mill wheel is static in this version.

The third-person views use the same camera and noon lighting: eye `[0,3.8,40]`,
target `[0,0.9,32]`, 800×533. The overview is 960×640, eye `[12,72,90]`, target
`[-8,1,22]`, presentation time 200. Final captures use the running game on the
RTX 3060 Ti; all seven ground materials loaded and the browser reported no errors.

| Before this slice | Review version |
| --- | --- |
| ![Before](images/greyhaven-brook-slice-before.png) | ![After](images/greyhaven-brook-slice-after.png) |

![Playable brook and western slopes overview](images/greyhaven-brook-slice-overview.png)

Verification: actual bridge–mill–western-bank travel and return; western-slope walk;
existing Wolfrun Climb and first-three-quests journey; four affected combat/loot
scenario replays; focused turf/current checks and scenery/export goldens; native
compilation and production browser/WASM build. The native shadow provider's focused
GPU test and CI/oracle pass ([render-engine #63](https://github.com/moritzbrantner/render-engine/pull/63)).
Existing profiling observations are recorded below. Full native gameplay/GPU
acceptance and the comprehensive E2E matrix were deferred; PR #644 stays open for
owner review.

To extend this work, author another small region's terrain rises in `landscape.json`
and coarse, stable-ID rock solids through the existing Blender/collision export.
Reuse the terrain materials, face-aligned rock skin, clustered roots and ground/path/
water masks; place local foam at actual disturbances. Check the region's intended
walk route alongside its art. The wider woodland-valley composition can then be
refined in the same way. Earlier sections below record the preceding checkpoints
and their then-open work.

## Earlier implementation notes

The village occupies a rounded, asymmetric basin with an adjoining northern lobe. Fixed-seed integer weathering varies the cliff outline and shoulders. The heightfield is still authoritative: scenery samples the same terrain, and the six existing switchback lanes override the weathering. This is separate from visual terrain tile LOD and the authored Redbrand Cave meshes.

`mmorpg-core/src/content/greyhaven_vale/brook.rs` authors Stillwater's upper inflow and rim outlet, the west-cliff waterfall and a narrow brook through the village, a timber footbridge, and a low drainage opening through the southern palisade. Its centimetre centreline supplies the shallow terrain bed and a `WaterChannel` footprint. Existing wading/swimming rules apply; foam motion is cosmetic. Each channel carries an authored downstream current (#667, `WaterChannel::current`: brook 0.6 m/s, inflow 0.9 m/s, outlet 1.2 m/s, tuning only) along its centreline, which floats and drifts debris, sliding props and boulders and carries swimmers and deep waders; see [floating and currents](#floating-and-currents-667). The upstream river enters the existing Stillwater ellipse; its outlet loops around the rim to the waterfall. Both upper channels share the lake's surface height. Neither water shape introduces another movement solver.

The bridge deck, approaches, rails and culvert are ordinary stable-ID colliders/ramps. Channel points and width participate in the immutable content revision. Rebuilding or recovering a zone therefore uses the same terrain, water and colliders; there is no protocol or canonical-state layout change.

`content/greyhaven/outpost-layout.json` adds three modest cottages using the existing collision authoring and textured Outpost kit. Four named residents reuse existing rigged villagers; they have no new quest or vendor interaction. Elden's daily route uses the open lane beside the northwest cottage.

Both clients use `mmorpg-presentation/src/brook.rs` for water ribbons, moving foam, wet banks, reeds and bridge timber. New caves continue to use the separate authored collision geometry described in [Redbrand Cave](REDBRAND_ENVIRONMENT.md). No collision streaming or hydrology system is introduced here.

## Floating and currents (#667)

Before each physics step the zone derives a water medium for every moving debris piece, sliding
heavy crate and rolling boulder whose centre lies over a `WaterVolume` and whose body reaches its
surface (`mmorpg-core/src/buoyancy.rs`): the surface, the water's density over the prop kind's
(`buoyancy::density`: crate 500, fence 550, barrel 650, heavy crate 700, powder barrel 850,
boulder 2,600 kg/m³) and the channel's flow at the piece. Physics Engine's per-body `Medium`
(physics-engine #525) adds the buoyancy and the drag toward the flow. The medium is never stored:
replay and canonical recovery rebuild it from the same positions and content. Pieces over ground
that dips below the floor half-space (the brook bed) pass through it, as units do, and in water a
piece settles only once it has all but stopped, so a bobbing piece settles at its float depth and
a drifting one where a bank or the brook's end stops it. Wood floats and drifts at about the
current's speed; a boulder sinks at a steady speed. Lakes and pools are still.

Characters stay kinematic (Decision 17, Atlas 5.1.i667): `water::current_push` adds the channel's
flow to a living player's controller velocity, none while the feet are less than 60 cm deep,
rising linearly to all of it at the 1.3 m swimming depth, all of it while swimming. Crossing the
shallow village brook is unaffected; a swimmer in a 1.5 m/s current drifts 3 m in 2 s. The
thresholds and current speeds are tuning, not approved numbers. Splash and ripple presentation
for floating props is not part of this slice.

`cargo test -p mmorpg-core --test world --locked water_current::` checks a lid floating, drifting and
beaching in the real brook, a crate settling afloat and a boulder sinking in Stillwater, and the
character rule, each with exact twin replay and midpoint recovery; the `vale-brook-float` physics
A/B workload ([PHYSICS_AB.md](PHYSICS_AB.md)) does the same on both backends.

## Focused validation

- `cargo test -p mmorpg-core --test world --locked -- vale_basin:: village_brook::`: all six climbs, rim trails, cave approach, bridge, shallow water exit, gate, resident alley, low culvert and checkpoint continuation.
- `cargo check -p mmorpg-client --locked`: native integration compiled.
- `cd web && bun run build`: WASM and browser production build.
- `cd web && bun test tests/scene-building.test.ts`: shared scene integration (before the final basin silhouette adjustment).
- Chromium gameplay walk across the bridge and an in-game overview capture; no page errors. Native GPU acceptance and full suites were not run.

The live Blender scene is `Greyhaven - Waterfall and Village 513`; the saved working project and browser capture are local artifacts under `artifacts/greyhaven-brook/`. Blender uses actual terrain samples and packaged cottage meshes; resident empties mark game NPC positions. The playable build remains the reference for vegetation, characters, lighting and water animation.

Shared convention resolution: `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

## Settlement art revision

The owner review of the first overview requested a more finished keep, less uniform terrain,
less rectangular defences, usable water joins, a better well position and a livelier square.

`content/greyhaven/authoring/fortifications.py` authors the stone keep, slate roofs, four
covered timber watchtowers, iron-bound open gate frames and faceted palisade in Blender.
It exports ordinary glTF with colour/normal textures to the committed
`web/public/authored/greyhaven-fort/` bundle. Both clients reuse their existing static bundle
loaders and shared Outpost placement. There is no new renderer, importer or asset cache.
Since #1742 each piece (the keep, each palisade side with its gates and towers, the mill, the
well, the bridge, the barn, the windmill, the Hollow's tents, the Redbrand camp and the Greyfang
threshold) is its own entry with four levels the script builds (no bevels and fewer facets,
then masses with their larger details, then masses alone); the native client selects them like
a placed kit's and draws the coarsest as the far shadow cascades' and the reflections' proxy.
The source script used to export simplified closed triangle meshes beside the art; since #683
the one collision generator makes every body collide as the hulls of the objects the exported
art draws (`structures.json`, [STATIC_COLLISION.md](STATIC_COLLISION.md)). The old wall IDs
remain; short additional wall sections and roofs have fixed IDs. Physics consumes triangles,
while conservative mesh bounds are used only for content placement checks. The rendered
triangles remain visible as a fallback if the art bundle cannot load.

The keep remains a closed building. Watchtowers have solid timber bases and covered lookout
platforms; this revision does not add tower interiors or ladder gameplay. The remaining
closed blockout houses now use the existing textured cottage kit too.

Physical knolls and rock outcrops break up the basin's flat floor and rim. Foundation areas,
spawn slots and the existing route lanes remain usable. Presentation relief is suppressed
inside the built settlement so buildings, residents and the channel share the actual ground.
The brook has a wider, deeper sampled bed; its waterfall starts on exposed floor and its
southern drain precedes the rising switchback. Road overlays subdivide and mask at the ford
rather than spanning the water. A focused presentation test samples the real rendered
terrain triangles across the entire water ribbon.

The well now stands at (11, 30) m, clear of the crossing and brook. A smaller visible gathering
square leaves the original spawn grid intact. A produce stall and eight more named residents
bring the total NPC catalog to 21 (20 in the Outpost, plus Farmer Osric). Four small flower
beds dress cottage fronts. Residents retain ordinary existing looks and interactions.

Revision checks: the 16 core basin/brook tests (including all four gates and a wall push),
`brook_water_clears_the_actual_terrain_triangles`,
`named_greyhaven_residents_have_presets_and_classes_their_weapons`, native
`every_placed_kit_entry_loads_from_the_live_bundles`, format and the browser/WASM production
build passed. The updated browser overview is `artifacts/greyhaven-brook/in-game-polished.png`.
The keep/gate/watchtower geometry and six authored colour/normal images are committed;
Blender is needed only to edit/re-export them, never to start the game.


## Connected water and north-side cave approach

The upper river enters Stillwater from the northeast; a separate outlet leaves the northwest
shore, runs behind Redbrand Hollow, follows the western rim and meets the waterfall's lip. Those two authored
channels use Stillwater's existing 11.15 m surface. Their beds are carved into core terrain;
nearby tree placement and presentation relief respect the same banks. Existing roads cross
as shallow fords. This removes the disconnected spring puddle without changing the shrine.
Flowing foam shows the authored directions; there is still no hydrology simulation.

The basin now has uneven crests and gullies instead of one level cliff lip. Named route
corridors, the village foundations, the lake and the farm apron retain their working levels.
All authored collision surfaces are passed through to scenery, including the small rock
crags and exact timber fallback surfaces, rather than only the original cave ID ranges.

Redbrand's north mouth and longer eastern approach are described in
[the environment authoring notes](REDBRAND_ENVIRONMENT.md#north-entrance-and-rounded-rock-mass).


For this connected-landscape revision, 20 focused core tests passed (cave collision and
recovery, both chambers, the old-mouth blocker, all basin routes, the longer cave approach,
water joins, upper ford and village traversal). The presentation clearance test covers the
lower brook and both upper channels; an additional core assertion keeps the outlet outside
Hollow wall bounds. Native compilation and the browser/WASM production build passed.
The live Blender context is saved as `artifacts/greyhaven-brook/connected-landscape.blend`.
A wide browser capture timed out on the software renderer; a smaller Chromium overview
then succeeded without page errors at `artifacts/greyhaven-brook/connected-landscape.png`.
Native GPU acceptance and full suites were not run. The source convention revision remains the one recorded above.


## Woodland-valley reference: first landscape pass

The owner's supplied reference guides the ongoing art work (Atlas 5.1.i513-4). Seven composed
ridge summits add unequal rock spurs and saddles above the original terrace. They are core
heightfield content, so walking and climbing use the same ground that both clients draw.
The protected foundations, switchbacks, farm, lake and road corridors retain their levels.
A full terrain-cell buffer around the water banks prevents taller adjoining triangles from
clipping the narrow upper channels.

Seeded patches of low scrub dress the shoulders using the existing nature bundle. Bushes
remain walk-through foliage and their separate seed does not reroll older placements.
The dirt tracks have a darker earth palette and a varying worn width inside the unchanged
road corridor; the small gathering patch now has a rounded, broken edge. Near and distant
road colour use the same worn-width function. These are presentation changes, independent
of authoritative movement and terrain LOD selection.

This is the first reference-directed pass, not a claim that the complete reference's visual
quality has been reached. Architecture details, woodland composition and lighting continue.

For this first reference pass, all 15 basin traversal tests and the shared presentation water
clearance test passed after fixing an observed outlet/terrain intersection. The browser/WASM
production build passed. Chromium walked the bridge and captured the updated overview with
all seven ground textures loaded and no page errors. The same Blender file now includes 512
instances of the actual game nature assets using shared WASM placement matrices. The
preview terrain materials remain simpler than the in-game PBR terrain. Full suites and native
GPU acceptance were not run; shared policy source revision is unchanged.

## Woodland composition and daylight pass

Three patchy groves now frame Stillwater's eastern shore, the Hollow's distant backdrop and
the southwest ridge. They append to core's existing jittered trunk generator with independent
fixed seeds, preserving earlier collider identities. Terrain height, road clearance, building
clearance and wet banks reject unsuitable placements; the highest spurs remain bare. This
adds 167 physical trunks (1,831 total). The existing bounded-content tree-count expectation
was updated to include the groves. Its procedural-footing assertion now distinguishes
conservative authored mesh bounds, bridge/culvert parts and explicitly placed cottage
plinths from boxes that derive their footing from terrain.

Shared nature presentation now mixes more conifers with broadleaf trees and varies canopy
height without widening the trunk footprint. Existing nature assets and their LOD selection
remain in use. The live Blender context contains 679 nearby nature instances at the exact
shared game matrices. Ground colours are muted olive/earth tones. Both clients use a
half-stop darker noon and reduced sky fill, retaining the existing day/night clock and cave
adaptation. The browser's fallback sky lighting receives the same adjustment.

This revision passed 16 focused basin/brook gameplay tests, the bounded deterministic
content test, native compilation, the browser/WASM production build and four existing
browser presentation tests. Chromium walked the bridge and captured
`artifacts/greyhaven-brook/woodland-lighting.png` with all ground layers loaded and no page
errors. The broad view remains hazier than the supplied reference; further atmosphere,
architecture and ground modelling are ongoing. No full suite or native GPU acceptance ran.
Policy source revision remains `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

## Millbrook architecture pass

The existing barn, farmhouse and windmill now share the authored Greyhaven bundle instead
of their procedural blockouts. `fortifications.py` models oxblood plank walls, barn bracing,
a closed loft hatch, limewashed farmhouse walls, timber windows, a chimney and slate roofs.
Four additional colour/normal PNGs describe painted boards and lime plaster. All geometry
is repository-authored and MIT-licensed; the existing glTF/static-bundle import path remains
unchanged. The windmill retains the shared animated sails and reduced-motion behaviour.
Blender shows a separate stationary sail preview, deliberately excluded from the export.

The buildings keep Millbrook's established footprint and 11 m terrace. Barn/farmhouse bodies
retain collider IDs 200/201. The square windmill box is replaced by a closed, tapered
20-sided static triangle mesh under its original ID 202. Roofs, chimney and axle housing
have meshes 65060–65064 of their own, generated from the art since #683. Physics consumes these through the existing authored-collision loader. The
resource manifest contains hashes for the normal glTF resources; content revision still
comes from immutable gameplay content, with no protocol/canonical-layout change.

The farmhouse has since become a walk-in farmhouse from the Outpost kit (#886,
[GREYHAVEN_REGION.md](GREYHAVEN_REGION.md#grass-and-houses)): its triangles left the
authored bundle, its roof and chimney meshes 65061 and 65063 left `greyhaven-fort.json`, and
collider 201 is no longer a box.

The focused physics test `millbrook_windmill_has_a_solid_round_footprint` walks through a
former square-box corner and then into the curved wall, checking the character reaches the
tower, stays out of the solid and can slide around it. That test and all 15 basin routes
passed. Native `every_placed_kit_entry_loads_from_the_live_bundles` and the final browser/WASM
production build passed; all eleven authored bundle resources match the manifest hashes.
Full suites and native GPU acceptance were not run. The buildings remain closed; this pass
does not add interiors, quests or farming rules. Shared policy revision is unchanged.

Chromium loaded the authored farm models and existing animated sails and captured
`artifacts/greyhaven-brook/millbrook-models.png` without page errors. This is an actual
in-game daytime view; the live Blender file also contains the new architecture. The wider
atmosphere and some older farm dressing (including the loading dock) remain for later art
passes within the same PR.

## Connected village tracks and clearer air

Two presentation-only foot tracks now connect the compact gathering patch to the four
existing road ends across the protected spawn lawn. Their slightly winding centrelines and
1.2 m half-widths are ordinary `Scenery::roads` entries appended by layout composition.
They paint the existing flat, walkable ground; core content, spawn capacity and movement
rules are unchanged. Near and distant ground use those same road entries. Seeded patches
of the existing masked path material blend the tracks into turf, and the gathering patch
uses a less pale earth colour.

Both clients use a 6 km atmospheric visibility distance with a more neutral haze tint and
milder colour separation. This reduces the uniform blue-grey veil over the nearby village
while retaining distant aerial perspective. Sky fill is slightly higher than in the previous
pass so shadowed timber and plaster remain readable. The sun, day/night clock, tone mapper,
cave adaptation and renderer are unchanged.

Native compilation and the browser/WASM production build passed. This is a presentation
pass; authoritative geometry and the successful farm/cave traversal checks from the earlier
passes are not rerun. Full suites and native GPU acceptance were not run. Shared convention
source revision remains `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

Chromium walked west/east across the gathering lawn, returned to the centre and crossed the
brook bridge without page errors. The updated in-game overview is
`artifacts/greyhaven-brook/village-tracks.png`; the live Blender terrain/road context was
refreshed from the same WASM scenery. The regular cliff/camp silhouettes are still visibly
short of the owner's reference and remain active modelling work.

The Hollow's nearly level enclosing walls have since been reshaped into broken ridges with
mossy shoulders; the rope landing and camp access remain usable. See the
[rock authoring notes](REDBRAND_ENVIRONMENT.md#broken-hollow-ridges) for collision, climbing
cue projection and the focused checks.

## Stillwater bank and outlet pass

The upper outlet now bends around Hollow in a sequence of broad, unequal reaches instead
of following long parallel straight lines. Its endpoints, lake level and waterfall join
remain the same. Core uses those points for both the water volume and the sampled bed;
shared presentation and the live Blender context read the same course.

Eight low rock clusters break up Stillwater's west, north and south banks: twenty-four
pieces of the crag kit's talus, placed in `content/greyhaven/dressing/vale.json` with stable
IDs 65070–65093. Their collision is generated from the art like the basin outcrops'
(`collision.py` into `greyhaven-dressing.json`, #683); physics loads it through the
existing immutable static-mesh path. The dock and shrine approach stay clear, and the
rocks avoid the existing lurker spawn points. The lake ellipse and its deep basin remain
unchanged; the outcrops break its visible shoreline rather than replacing water physics.

The stream banks now have unequal widths and a textured height blend into the surrounding
ground, using the existing masked mud layer. No new shader, renderer, streaming system or
movement authority was introduced. Content revision follows the changed immutable geometry;
protocol and canonical layouts are unchanged.

Focused checks passed: `cargo test -p mmorpg-core --test village_brook --locked`,
`cargo test -p mmorpg-presentation --lib brook_water_clears_the_actual_terrain_triangles --locked`,
and the browser/WASM production build. Full suites and native GPU acceptance were not run.
Convention source revision remains `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

Chromium walked the Lakeshore switchback to the dock approach without page errors. The
capture `artifacts/greyhaven-brook/stillwater-banks.png` shows the textured bank clusters,
reeds and open dock; a final small outlet bend adjustment followed the capture. The live
Blender context includes all twenty-four bank rocks and the current shared terrain/nature
placements. The existing blocky cover over the Sunken Shrine remains a visible art issue
for the next terrain pass; the full reference direction remains in progress.

## Continuous rock cover above the Sunken Shrine

The seventeen separate roof boxes over the flooded cave made a visible staircase through
Stillwater's eastern shore. `content/greyhaven/authoring/sunken_shore.py` now authors closed,
coarse rock sections with matching cross-sections at cell boundaries. Their stable IDs
580–596 remain unchanged. The resulting `sunken-shore.json` is embedded by
`shrine::collision_meshes()` and added to the same authoritative static-mesh definition as
Redbrand and the fortifications. The old roof-box generator is removed.

The cover rises out of the lake into the shore as a continuous shelf, widens over the air
room and meets dry ground beyond it. The existing tunnel ceiling and higher air-room
vault, shrine kit, flooded route, air pocket and relic quest are retained. Shared roof
presentation uses the same rock/moss palette in world space across adjacent cells;
the existing exterior cutaway still works. The shrine kit retains its vaulted interior
ceiling; a duplicate rock underside is omitted there. Redbrand keeps its one-sided textured
ceiling.

Focused checks: all six `sunken_shrine` gameplay tests passed, including swimming to the
relic, breath recovery and checkpoint continuation. The surface-walk test now also walks
above several cells and the air room, checking support, dry state and no relic retrieval.
The two shared cave cutaway/ceiling tests passed. Full suites and native GPU acceptance
were not run. Convention source revision remains unchanged.
The final browser/WASM build passed. Chromium again reached the dock approach without
page errors; `artifacts/greyhaven-brook/stillwater-shelf.png` shows the joined shore cover
instead of the stepped boxes. The live Blender project contains the shelf and 699 current
nearby nature instances. The in-game capture precedes the final interior-only ceiling
deduplication; the exterior geometry is unchanged by it.

## Eastern ridge and supported background woodland

The eastern ridge now has an unequal toe, buttresses, gullies and a broken crown on the
same authoritative heightfield as the northern escarpment. The Marsh Pass lanes, their
neighbouring terrain cells and the marked hard climbing strip retain their previous
profiles. Where the north and east landforms overlap outside the valley corner, core joins
their heights rather than cutting the eastern crest down to the northern toe. No water,
region boundary, quest or movement solver changes.

Physical trunks are rejected on unsupported ridge faces, including isolated peaks. The
floating-tree candidates traced in the cave view were decorative background trees. Their
placement now checks the drawn ground, including the relief beyond the playable boundary,
and rejects steep or sharply varying footing. The existing background-forest target is
filled from more suitable candidates; this does not add client collision or tie authority
to visual terrain LOD.

Focused checks: the Marsh Pass/island round trip, reed ford and ordinary-walking barrier
passed; the marked marsh climbing route passed; the browser/WASM production build passed.
Full suites and native GPU acceptance were not run. The existing legacy A/B failure remains
unresolved. Convention source revision remains `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

The final export retains 700 decorative background trees after slope rejection and
replacement sampling. The wider live Blender context contains 1,457 current nature
instances. Chromium completed the village crossing without page errors and captured the
whole area in `artifacts/greyhaven-brook/greyhaven-eastern-ridge.png`. The distant cliff
materials and overall lighting still look flatter than the owner's reference; the broader
visual direction remains in progress.

## Rock detail in the distant enclosing cliffs

The coarse terrain level previously drew every face with baked vertex colours. That made
the enclosing escarpments read as flat walls in the whole-area view despite their changed
profiles. `mmorpg-presentation::tiles` now routes its steep coarse triangles into the
existing rock material, with the near layer's face-aligned UVs and tangents while retaining
the terrain's smooth normals. The same triangle positions
and eight-metre sampling remain; gentle ground, roads, fields and skirts retain their
existing flat material. Rock faces replace their original coarse faces rather than adding
a coincident overlay. Both clients reuse their existing textured-ground material batches.

Tile dimensions, near/far selection, residency, prefetch, eviction, chunk coverage and skirts
are unchanged. This is presentation material selection, separate from authoritative
collision and subsequent collision streaming. No shader, renderer, asset bundle or cache
framework is introduced. The authoritative content revision remains
`16996712026689241795`; only presentation identity changes. Protocol/canonical layouts do
not change.

Focused checks passed: the four `terrain_tiles` tests (including surface/texture attributes,
coverage and skirts), the five browser scene-building tests and the browser/WASM build.
Full suites and native GPU acceptance were not run. Legacy A/B CI failures remain unresolved.
Convention source revision remains `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

An intermediate pass used a six-metre rock repeat; the authored-scale correction below supersedes it.
Chromium completed the village/bridge crossing without page errors and saved
`artifacts/greyhaven-brook/distant-rock-detail.png`. The wide view still exposes repetitive
cliff shading and overly broad distant paths; the reference art direction remains in progress.

## Keep silhouette and finished elevations

The Blender fortification source now covers the full keep hall with its slate roof rather
than leaving broad flat strips beside the earlier narrow roof. Two projecting stone dormers,
two capped chimney stacks, ridge/eave trim, shutters and window crossbars break up the front.
Side and rear elevations receive recessed, framed windows and return buttresses too.
The hall remains closed, with the existing portal and surrounding lanes unchanged.

The existing roof mesh keeps ID 65000. Four new simplified closed meshes, IDs 65065–65068,
cover the two stacks and dormers; fine window/roof trim remains presentation detail.
The ordinary shared glTF bundle and collision JSON are regenerated by `fortifications.py`;
there are still thirteen bundle resources, and the fortification JSON now has 71 meshes.
Content identity follows the immutable geometry hash; protocol/canonical layouts do not change.

Focused checks passed: native loading of every placed kit entry, deterministic bounded
Greyhaven content reconstruction and the browser/WASM production build. Chromium walked
the village crossing without page errors and captured the loaded keep in
`artifacts/greyhaven-brook/keep-roof-detail.png`. The live Blender project has the same
architecture and now previews terrain rock with the existing packed game maps at six-metre
scale. This local preview is not a replacement for the playable render. Full suites/native
GPU acceptance were not run; the legacy A/B CI failure remains unresolved.

## Fuller woodland edges and spawn clearance

Two appended fixed-seed rim groves continue the woods behind the western ridge and below
Millbrook. They add 145 collidable trunks using the existing tree authoring, road/structure
clearance, water exclusion and shared mixed-species nature kit. Earlier grove ordering stays
unchanged. The live Blender context now contains 1,590 current nature instances using the
same placement matrices as the game.

The content check also caught the produce stall's awning overlapping the spawn plaza by
six centimetres. Its origin moves half a metre south, retaining its compact-square placement
while clearing every spawn slot. The existing full 512-slot spawn test now passes, as does
the Wolfrun climb traversal. The browser/WASM production build passed.

The nine-test `greyhaven_vale` file initially returned four passes and five failures. A
comparison with the preceding committed content reproduced all five failures. The plaza
failure is fixed here; four pre-existing assertions remain unresolved (square palisade gaps,
overlapping conservative structure bounds, an old road-clearance assertion, and contiguous
tree numbering). No assertion was removed or weakened. These are in addition to the already
reported legacy A/B failure; full suites and native GPU acceptance were not run.

The woodland overview is `artifacts/greyhaven-brook/woodland-edges.png`; Chromium completed
the village/bridge crossing with all seven ground layers loaded and no page errors.

## Stone well and winding frame

The simple well prop is replaced in the existing fortification glTF by a stone-lined shaft,
oak winding frame, crank, hanging rope and slate canopy at the same dry (11, 30) m location.
Its old square box is replaced by a closed sixteen-sided static mesh with the same stable
ID 107; roof 65069 blocks the larger overhead canopy. The shaft remains a closed gameplay
prop. The source exports 73 simplified meshes and the same thirteen resource files; both
clients use the existing bundle and procedural fallback paths.

Focused checks: deterministic bounded content reconstruction, native loading of every kit
entry and the browser/WASM production build passed. Chromium entered over the bridge,
approached both sides of the well and walked around it: contact stopped 1.28–1.29 m from
the centre, including the character radius. No page errors occurred; the loaded art is
captured in `artifacts/greyhaven-brook/well-detail.png`. The procedural fallback also matches
the new body and canopy dimensions.
Full suites and native GPU acceptance were not run. Previously reported content assertions
and legacy A/B failures remain unresolved.

## Broad northern summits and saddles

The enclosing northern escarpment now varies at a broader landscape scale, with a 26–56 m
summit/saddle profile and a toe meandering up to sixteen metres from its former line.
Fissures follow the ribs instead of varying across a two-dimensional grid of small crest
dimples. The extended southern toe meets the existing Vale hills without cutting a step.
The Highland Pass and marked climbing strip retain their original terrain profiles and
full-cell shoulders, blended into the new enclosing rock. The plateau, stronghold and
lookout remain in their existing places; no world area or gameplay system is added.

This remains the same fixed-integer authoritative heightfield, shared by rendering and
physics. Its content revision is derived from the changed samples; recovery and visual LOD
paths are unchanged. The live Blender terrain and 1,589 nature instances are refreshed from
the same game export, with the packed game rock maps retained for authoring context.

Focused checks passed: the two Highland gameplay tests (stronghold journey and return,
and a player stopped by the escarpment), format and the browser/WASM production build.
Chromium crossed the village bridge without page errors, loaded all seven ground textures
and captured `artifacts/greyhaven-brook/northern-saddles.png`. The first capture attempt
left no artifact and was confirmed stopped before the successful retry. Full suites and
native GPU acceptance were not run; the previously reported failures remain unresolved.
The wide scene still needs further cliff, ground and lighting refinement to match the
owner's reference. Convention source revision remains
`625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

## Authored basin buttresses and talus

> **Superseded by world dressing (#683).** These rocks, the brook spurs (65128–65136) and the
> three basin crags (65030–65032) are now the crag kit's sculpted outcrops, placed at the same
> sites by `content/greyhaven/dressing/vale.json` on the ground beneath them. Their collision
> is generated from the outcrops' `collisionMesh` into `greyhaven-dressing.json` (see
> [STATIC_COLLISION.md](STATIC_COLLISION.md)), and `fortifications.py` no longer authors them.
> The history below describes the earlier hand-authored slabs.

Three rock clusters interrupt bare cliff feet northwest of the keep, beside the western
basin edge and before the southern cliff. Each combines a leaning main slab with two lower
talus pieces, authored in `fortifications.py` as closed, simplified indexed meshes with
stable IDs 65094–65102. Their roots are buried into the existing ground and the upper slabs
lean back into the enclosing cliffs. The placement leaves gates, the Hollow approach,
switchbacks, the South Road and the watercourse clear.

The collision JSON now contains 82 meshes. Physics loads the new pieces through the existing
immutable static-mesh path; shared presentation draws these exact facets with the existing
rock PBR material and the existing strata/moss landscape palette in both clients. They stay
independent of the settlement glTF and terrain LOD, and remain visible through the shared rock presentation without a new asset dependency.
The settlement glTF/resources are unchanged. The live Blender scene includes the same nine
new pieces with the game rock maps for context. No new format, renderer, cache or spatial
index is introduced; only content identity changes.

Focused checks passed: the existing brook/bridge/ford/gates/culvert/recovery gameplay check,
a new character walk that hits the northwest slab and then returns to the open Hollow
approach, the South Climb traversal, format and the browser/WASM production build. Full suites/native GPU acceptance
were not run; the previously reported content assertions and legacy A/B failures remain.
Chromium walked out through the north gate to the new rocks, loaded all seven ground
textures and captured `artifacts/greyhaven-brook/basin-buttress.png` without page errors.
The overall reference direction remains in progress, particularly ground variation and
lighting. Convention source revision remains
`625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

## Walkable folds in the northern apron

Three gentle terrain mounds interrupt the empty floor north of the settlement. The main
rise is about two metres high on the four-metre lattice, with two lower folds nearby.
Their authored footprints stay clear of the keep/palisade foundations, spawn plaza,
Hollow Road, switchbacks and lake. The settled Outpost floor remains level.

These are fixed-integer core terrain samples, used by physics and both clients through the
existing content path. They are not a visual displacement that the character could walk
through. No collider type, wire layout, visual LOD or streaming mechanism changes.
The live Blender terrain and nature context are refreshed from the game export.

Focused checks passed: the slab/Hollow approach gameplay test now also walks onto the
knoll's crown and returns to the level Hollow Road; format and the browser/WASM production
build pass. Chromium walked through the north gate to the rocks and captured the ground
folds in `artifacts/greyhaven-brook/northern-ground.png`, with all seven ground textures
loaded and no page errors. Full suites/native GPU acceptance were not run; the previously
reported content assertions and legacy A/B failures remain. The broader art direction is
still in progress. Convention source revision remains
`625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

## Daylight sky fill and relief contrast

Native and browser lighting now reduce diffuse sky fill smoothly from 0.9 at the horizon
to 0.65 at a fifteen-degree sun and above. Direct sun, exposure, fog, shadow reach and the
zone clock remain unchanged. Night fill stays at 0.9; full cave adaptation retains 0.1.
The browser's character-selection stage keeps its previous studio fill, and its no-sky
world fallback uses the same daylight adjustment as the atmosphere path.

This is a client lighting composition change through the existing render-engine APIs;
there are no new shaders, renderer features or authoritative content changes. The aim is
to retain shadow and surface contrast across the enclosing rock, foliage and settlement
rather than washing their dark faces with almost the same sky fill at every hour.

Focused checks passed: the native sun/moon clock check, format and the browser/WASM
production build. Full suites and native GPU acceptance were not run. Previously reported
content assertions and legacy A/B failures remain unresolved. The overall reference art
direction remains in progress. Convention source revision remains
`625cb04ca568aebc8d45c90033e107a05e9bd2a0`.
The afternoon in-game view is `artifacts/greyhaven-brook/daylight-contrast.png`. Chromium
completed the village/bridge walk with all seven ground layers loaded and no page errors.
The reference still calls for further asset and ground-cover refinement; this lighting
adjustment is incremental, not visual acceptance of the whole scene.

## Authored fern ground cover

The existing Blender source now includes a reusable fern model with seven curved fronds,
folded paired leaflets and three muted, rough leaf materials. Twenty plants form four
explicit patches on level ground near the northern rocks and grassy rises. Roots begin
below the grass surface, and the patches leave the roads and building approaches clear.
This is passable foliage; no solid collider is added.

The plants are ordinary opaque, two-sided geometry in the existing settlement glTF. Both
clients use the same current import/material path, without leaf-card alpha textures, new
shaders, a vegetation engine or another cache. The bundle still has thirteen resource files;
its mesh buffer and manifest change, while collision JSON and authoritative content revision
`17879384104603456020` remain unchanged. The plants are static in this slice; wind animation
and plant-specific LOD/streaming are not introduced.

Focused checks passed: native loading of every placed kit entry, the browser/WASM production
build and export inspection of the three leaf materials' two-sided/rough settings. Full
suites and native GPU acceptance were not run. Previously reported content assertions and
legacy A/B failures remain unresolved; the reference art direction remains in progress.
Convention source revision remains `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.
Chromium walked through the fern patch and onward to the rocks, with all seven ground
textures loaded and no page errors. The final placement is captured in
`artifacts/greyhaven-brook/fern-ground-cover.png`; the same patch is visible in the saved
live Blender scene.

## Mixed woodland at the northern cliff feet

Four appended fixed-seed groves fill parts of the sparse northern backdrop and the ground
behind Redbrand with the existing mixed-species nature kit. Unlike the raised rim groves,
these may root on the low valley floor. Existing support, road, structure and water checks
remain; overlapping old trees are retained, and new trunks leave at least 1.5 m of separation
along one ground axis. The earlier tree order is preserved. No new renderer or spatial index
is introduced.

The pass adds 236 collidable trunks, bringing the zone to 2,202. Export comparison confirmed
all 1,966 earlier trunk IDs, positions and sizes are unchanged. The existing deterministic
content test's expected authored-tree range moves from at most 2,000 to 2,500 for this
requested woodland increase; the runtime content cap is unchanged, and no new performance
gate is added. Core still owns every new trunk. Content identity changes through the
existing immutable hash; no protocol/canonical layout changes occur.

Focused checks passed: deterministic bounded content reconstruction, the walk from Hollow
into the north cave entrance, format and the browser/WASM production build. Chromium
crossed the village bridge and captured `artifacts/greyhaven-brook/northern-woodland.png`
with all seven ground textures loaded and no page errors. The live Blender nature context
now contains 1,827 exact current bundle instances. Full suites/native GPU acceptance were
not run; previously reported content assertions and legacy A/B failures remain. The wider
reference direction remains in progress. Convention source revision remains
`625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

## Weathered timber bridge

The Blender settlement source now dresses the existing brook crossing with individual
bevelled oak planks, iron pegs, collared posts, fitted handrails, diagonal braces and timber
stringers. Grain follows the long axis of the timbers. The planked approaches match the two existing
ramp wedges, with low bedded stone sills at their bank ends. The deck stays at the same
physical height with the same clear crossing.
No authoritative collider, terrain sample or content revision changes in this pass.

The model is in the existing settlement glTF and reuses its wood and iron materials; the
bundle still has thirteen resources. Shared presentation tags the old complete procedural
bridge as an Outpost fallback. It remains drawn while the art is unavailable, and hides only
when the existing settlement readiness flag is true. Water, banks and culverts stay outside
that fallback group. Both clients use the established kit readiness path; no new asset loader,
cache or renderer feature is introduced. Older bridge preview objects are hidden in the live
Blender file so the authored model is shown without overlapping geometry.

Focused checks passed: native loading of every placed kit entry, a shared presentation check
that switches between the procedural crossing and loaded art while retaining culverts,
format and the browser/WASM production build. Full suites and native GPU acceptance were
not run. Previously reported content assertions and legacy A/B failures remain unresolved;
the overall reference art direction remains in progress. Convention source revision remains
`625cb04ca568aebc8d45c90033e107a05e9bd2a0`.
Chromium walked across and back onto the loaded bridge, with all seven ground textures
loaded and no page errors. The final planked approaches and rail bracing are captured in
`artifacts/greyhaven-brook/timber-bridge.png`; the live Blender file contains the same model.


## Cliff projection and distant surface detail

A coarse vertical face could select a top projection from its smoothed terrain normals.
That collapsed texture variation along its height. Coarse rock now chooses its projection
from the actual triangle direction while retaining the smoothed normals for lighting.
A focused regression reproduces the collapsed scale before the fix and confirms vertical
metre scale afterward. The rock repeat is also restored to the bundle descriptor's authored
2.7 m; the live Blender terrain/buttress preview uses that scale too.

The visual comparison also showed that full normal-map detail produced a strongly repeated
bump pattern on the distant enclosing walls. Coarse rock therefore uses its existing far
material flag to retain colour and roughness textures without the near normal/occlusion maps.
Near terrain, cave surfaces and other fixed rock retain both maps. Native and browser
bind the same material distinction through existing renderer APIs; the browser keeps UVs on
its separate coarse-rock batch. No shader, renderer feature or new texture asset is added.

Triangle positions, terrain tile size, sampling, residency, chunk coverage and skirts remain
unchanged. This is surface projection and detail selection, separate from authoritative
collision and collision streaming. Authoritative content revision remains
`14998568572822554775`; presentation identity follows the changed UV/material fields.
Protocol/canonical layouts do not change.

Focused checks passed: the projection regression, all four terrain-tile checks, all five
browser scene-building checks including uploaded coarse-rock UVs, native ground texture
imports/mip chains, TypeScript checking, format and the browser/WASM production build.
Full suites/native GPU acceptance were not run; the previously reported content assertions
and legacy A/B failures remain. Convention source revision remains
`625cb04ca568aebc8d45c90033e107a05e9bd2a0`.
The final overview is `artifacts/greyhaven-brook/cliff-projection.png`. Chromium completed
the village crossing without page errors and reported both near `rock` and coarse
`rock-far` batches with all seven texture layers loaded. The large repeated bumps are
reduced; some texture repetition remains in the very wide view, so this is not visual
acceptance of the complete landscape.

### Village brook bends and shingle

The immutable `brook::COURSE` now includes smaller alternating bends between the
bridge and the south drainage opening, and along the downstream reach. The bridge
crossing, culvert point, waterfall connection, water level and channel width retain
those authored positions/values. The same points drive the authoritative bed cut,
water volume and shared visual ribbon; neither client invents a separate route.
Two-metre ribbon subdivisions give each edge small world-space variations inside
the authoritative width. Adjacent segments share their endpoint positions, and the
wet mud overlay follows those edges.

Shared presentation adds scattered low shingle clusters beside the village brook.
The existing blob shape and rock material are reused in one combined draw. Pebbles
are partly buried in the sampled terrain, skip steep supports and the bridge
landings, and are decorative rather than movement blockers. Their tops are roughly
12 cm above the ground, with the mud overlay covering their bases. These are small
bank details; the water surface and its junction with the coarse terrain still need
further refinement. This pass does not add hydrology, collision streaming or a water
renderer.

The current content revision is `17140007599132759617` (automatically hashed);
protocol/canonical layouts are unchanged. The live Blender context contains the
updated terrain, exact shared brook ribbon and 11,760-triangle shingle mesh.
Focused checks: both `village_brook` gameplay tests and the shared terrain/water
clearance test passed, along with the browser/WASM production build. Convention
source revision remains `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.
The final close view is `artifacts/greyhaven-brook/brook-banks.png`: Chromium crossed
the bridge with all seven ground layers loaded and no page errors. The bend and
uneven edge are visible, but a hard dark strip beneath the water still makes the
water/ground junction look artificial. Resolving that junction remains necessary;
this small bank-detail pass is not acceptance of the complete stream or landscape.

### Shallow village water and modelled reeds

The broad dark strip under the brook was confirmed to be its shadow: temporarily
excluding blended materials from the provider's shadow pass removed it in the same
playable view. Toggling a three.js mesh's `castShadow` flag was inconclusive because
the provider's custom pass collects materials directly. Both diagnostic dependency
edits were restored; no provider/shader or dependency-pin changes are shipped.
TODO: blended water still casts an opaque shadow through the existing material path;
per-object shadow controls need to be respected by the rendering provider.

Greyhaven's narrow village brook now uses an explicit `BED_DEPTH` of 35 cm rather
than the previous 65 cm cut. This reduces the exaggerated separation between the
water surface and its shallow banks while retaining an authoritative terrain bed.
A 25 cm trial failed the existing clearance assertion beside the protected spawn
plaza and was discarded; 35 cm passes. The upper river cut, lake depth, water levels,
channel width, bridge and culverts retain their existing definitions.

The six existing reed patches now have nine curved, folded leaves each, with brown
seed heads on the stems. The opaque leaf faces show from both sides and use the
existing shared procedural geometry/material batching. Stems sample their individual
root positions on the real terrain. The live Blender context includes these exact
game meshes, the revised bed and the repositioned shingle.

Current content revision: `5606192899733454897`; protocol/canonical layouts are
unchanged. Both `village_brook` gameplay tests passed, including the bridge, ford,
gates, culvert and recovery. The shared water/terrain-clearance test and production
browser/WASM build passed. Chromium completed the crossing with all seven terrain
layers loaded and no page errors. The final view is
`artifacts/greyhaven-brook/brook-shallows.png`; the broad dark strip is reduced, but
the renderer's opaque water-shadow behaviour remains. Full suites and native GPU
acceptance were not run. Convention source revision remains
`625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

### Cottage and brook ground cover

The settlement Blender source now contains a reusable `grass_clump` model: nine
curved blades with folded centres, muted green and dry-tip material variants, and
opaque two-sided leaf surfaces. It adds 106 clumps in nine small authored patches
beside the cottages and brook. The explicit game-space anchors were sampled from
the existing WASM `surfaceY` export at content revision `5606192899733454897`, with
roots 3.5 cm below that surface. Existing road and structure footprints were given
30/35 cm clearance margins when choosing the anchors. If these local ground heights
or buildings change, revisit the anchors in `GROUND_COVER` in the Blender source.

These are ordinary passable foliage in the existing settlement glTF, not a new
scatter/cache/vegetation framework. The frozen Outpost grass package and its
provenance remain unchanged. The export has 20 material primitives and the same 13
resources (the existing textures plus the geometry buffer); no new texture package
or collision geometry is introduced. The authoritative content revision remains
`5606192899733454897` and protocol/canonical layouts are unchanged. The current live
Blender world contains the new clumps.

The native live-bundle import check and browser/WASM production build passed.
Full suites and native GPU acceptance were not run. Convention source revision:
`625cb04ca568aebc8d45c90033e107a05e9bd2a0`.
The requested fresh in-game close-up is
`artifacts/greyhaven-brook/latest-brook-ground-cover.png`, captured after the bridge
crossing with all seven terrain layers and no page errors. The clumps' spacing is
still fairly regular; loosening those groupings remains part of the art pass.

## Revised landscape target (owner brief, 2026-11-06)

The concept is the geographic and visual target; the latest wide game capture is the
baseline. Prioritize large shapes before decorative detail:

1. Replace the uniform crater walls and repetitive rocks with irregular cliffs,
   slopes, scree, gullies and traversable terraces.
2. Make the western valley, slopes and northern wilderness substantially more wooded,
   with varied species/heights and natural clusters.
3. Put Stillwater against the western cliffs in forest, connect it to the existing
   waterfall/brook, and remove the river that circles the valley.
4. Replace Redbrand's large rear rock mass with a small cave hideout, palisade,
   campfire and a few shelters; retain its approved far-side entrance orientation.
5. Add northeastern abandoned mining ruins, a ruined watchtower, collapsed buildings,
   mine entrance, carts and a bridge across a ravine, connected by natural paths.
6. Use muted ground and stone, darker forests, directional light/shadow and atmospheric
   depth. Preserve existing gameplay, structures, collision and terrain ownership.

Keep new geographic data in committed JSON where practical. Compare matching wide
Blender/game views and refine the largest differences. Use focused geographic/gameplay
checks and the existing performance baseline/profiler; do not add a new performance gate.
This larger target remains in progress; the earlier prop passes are not completion.

### Western Stillwater checkpoint

Stillwater's centre is now game `(-87,-53)` metres. The existing shrine and shoreline
geometry are placed by one core-owned half-turn with offsets `(-32,-108)` metres.
Those offsets preserve the 4 m terrain lattice; an initial off-grid placement was
rejected after it obstructed the shrine swim. Authored collision JSON and stable IDs
are retained. The same placement moves the shrine kit, water/air pocket, quest area,
shore rocks and lake creatures. Hollowpine Reach's eastern name boundary is moved
west of the relocated altar so the named shrine remains disjoint. Three northern
Wolfrun wolf posts move south within the woods; no creatures or quests are added.

`content/greyhaven/landscape.json` now stores the village/inflow/outlet polylines and
the Lakeshore/Wolfrun Ridge paths. `landscape.rs` parses this committed data once;
terrain cuts, authoritative water and shared presentation read those same points.
The outlet stays west of Greyhaven rather than encircling the valley. Existing terrain
lanes remain authoritative under the lake's rounded shore apron. The dock is on the
northern shore; its existing plank ramp now follows the dock position and quarter turn
rather than retaining a fixed eastern-shore coordinate. The lake placement metadata
still uses the existing Rust constants; further landscape authoring consolidation is
pending. No new renderer, spatial index or collision-streaming system is introduced.

All 13 focused core checks passed (`sunken_shrine`, `water`, `village_brook`), including
swimming to the relic, the air pocket, roof walk, wading/diving/drowning, bridge/ford/
gate/culvert/recovery and a full walk from Greyhaven through Wolfrun to the dock.
The browser/WASM production build passed. Current content revision is
`5643289760283480598`; protocol/canonical layouts are unchanged. Convention source
revision remains `625cb04ca568aebc8d45c90033e107a05e9bd2a0`. Full suites, native GPU
acceptance and the revised landscape performance comparison have not run.

### First-version ridge and basin pass

`landscape.json` now includes `basin.lobes` (centres, ellipse radii and shoulder widths
in Q10) and `northernRidge.sections`. Each northern section has an X coordinate and
eight `[Z, height]` points, in centimetres, ordered south to north. Adjacent sections
interpolate on the existing 4 m authoritative heightfield. The profiles form uneven
foothills, rock faces, benches, crowns and lower saddles instead of a continuous
narrow wall. Seeded, directional gullies weather those profiles. The basin's broader
shoulders retain the village floor and fade back to the original waterfall attachment.

The Highland Pass lanes keep their heights. Their shoulders extend the ledges' own
heights, rather than preserving the old 40 m wall around every lane. The approach
stays clear and the marked hard climbing face retains its established profile.
Tree support checks cover the full expanded ridge face. No extra terrain lattice,
collision mesh system, renderer, LOD system or performance gate is added.

Focused checks passed: all three Highland tests (the stronghold round trip, barrier
beside the pass, and a new walk across the western rock terrace), the three village/
brook/lake-route checks, format and the browser/WASM build. The final shared content
revision is `2342607497514274074`; protocol/canonical layouts are unchanged. Full
suites, native GPU acceptance and a frame-time comparison against the performance
baseline have not run. The same-camera in-game overview is
`artifacts/greyhaven-brook/first-landscape-version.png`; the live Blender scene is
saved in `artifacts/greyhaven-brook/connected-landscape.blend` (local authoring state).
Convention source revision: `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

The review image is checked in as [the first-version overview](images/greyhaven-first-landscape.png).

The owner requested a first GitHub version and a pause after pushing it. The denser
forest pass, smaller Redbrand hideout, northeastern mining ruins/ravine bridge and
remaining material/atmosphere work are deferred for review. This checkpoint is not
completion or visual acceptance of the full revised concept brief.

### Local vegetation and water candidate

The visual candidate adds shared, instanced grass clumps and woodland understory
through the existing presentation batcher. Ferns have arched stems and paired
leaflets composed from the existing blade primitive. Placement samples rendered terrain and
excludes roads, farmland, structures, water and steep slopes. These plants have no
colliders and do not change the saved nature placements or terrain LOD selection.

Lake-bed dressing follows the elevated terrain rather than world zero. The lake
surface has depth-dependent vertex colour, and visible lake/channel edges are
clipped against rendered ground. The authored water volumes, heights and geography
remain unchanged. The local figure download also includes Tanner Hilda's base
outfit, which the loader requests before applying her skin variant. Coarse steep
faces retain the existing rock PBR material from the cliff pass; terrain samples, tile sizes, skirts and streaming are unchanged.

Local comparison artifacts are under `artifacts/greyhaven-visual/`, using matching
western-lake, woodland and valley cameras. WSL's default llvmpipe software path was
too slow for the comparison; the existing D3D12 driver exposes the ThinkPad's Intel
Arc 140V instead. Measurements through that WSL path remain provisional and do not
establish native Windows or desktop GPU performance.

### Western and northern canopy; lower Redbrand exterior

Five additional forest patches in `content/greyhaven/landscape.json` now populate
western lake woodland, the western valley and northern terraces. The existing
integer jittered-grid generator appends their trunks after older trees, preserving
older identities. Water, roads, structures, unit posts and walkable gaps remain
clear. Existing nature assets and their species/height variation are reused;
Greyhaven now contains 2,652 authoritative trees. The live Blender context was
refreshed from the shared WASM instance matrices.

The same JSON contains Redbrand's Blender roof profile. Its three oversized spires
were removed and the outer rock shoulders narrowed; floor, shelf, interior contact
planes and approved north entrance remain. `authoring/redbrand.py` exports the
simplified closed collision meshes to `redbrand.json`; clients texture those
surfaces through the existing rock presentation. The smaller exterior is a step
toward the hideout: its palisade, campfire and shelters are still pending.

Focused checks passed: deterministic bounded content, three highland traversal
checks, three brook/lake checks and both cave traversal checks. The browser build
and error-free overview capture preceded the lower roof edit; final game rendering
and before/after performance comparison for this pass remain pending. Mining ruins,
further cliff refinement and full visual acceptance of the concept remain open.

### Redbrand north-entrance camp

`landscape.json` now places three canvas shelters, six angled stockade segments and
one campfire around the approved north-side entrance. Camp geometry uses game
metres in Blender; its `clearing` uses the terrain generator's centimetres.
A six-metre gap continues
onto the existing cave approach. The Blender fortification source reuses its oak
and draped-canvas materials, joins the new art into the existing static bundle and
exports ten simplified closed collision meshes (IDs 65111–65120). Tree roots are
cleared against the camp bodies without renumbering the surviving older trees.
The fire uses the shared animated flame and warm point-light presentation.

The focused cave test now walks from outside the camp, through the gate and into
the chamber, and confirms that the stockade blocks beside the gate. All three cave
tests and the production browser/WASM build passed. The live Blender scene is
saved with the new camp and an entrance-facing view. This delivers the hideout's
requested camp pieces; broader terrain refinement, the northeastern mining area
and the full concept/performance comparison are still pending.

Compared with the preceding checked-in fort bundle, the camp keeps the same 20
material primitives and adds 7,524 rendered triangles (103,092 → 110,616); its binary
buffer grows from 7,583,912 to 8,098,672 bytes. This is an asset-size comparison,
not a frame-time measurement or a new budget.

![North-side Redbrand camp in the running browser game](images/redbrand-hideout.png)

The game capture showed no page errors. It exposed trees rooted just beyond the
first camp clearing; extending that authored clearing up the approach removed
the canopy obstruction. The final image shows the open gate, three shelters,
shared campfire and north entrance. The roof/rock transition still needs visual
refinement as part of the remaining natural-geography work.

Deterministic scenery/export fixture checks passed and recorded the new hashes.
The existing WASM scenery JSON limit moved from 1.5 MB to 1.6 MB for the requested
forest density and camp content (measured 1,548,250 bytes). No new gate was added.

## Combined collision integration checks (#644)

The ridge path now follows Stillwater's western shore before branching toward the Hollow,
keeping the entire trail outside the lake. Gate clearance is checked against actual authored
surfaces on both physics backends: each opening remains centred and 4.4 m wide, and a player
capsule fits through it. Composite mesh bounds are no longer treated as solid boxes in the
legacy content assertions; underground shrine pieces and the supported brook crossing retain
their separate vertical layers. Tree IDs remain ordered and unique after rejected placements.

These checks resolve the earlier square-palisade, overlapping-bounds, road-clearance and
contiguous-tree assertions reported above. The existing brook, gate, culvert and lake approach
walks also pass. Scenario and scenery fixtures follow the combined authored content.

## Brook visual-quality slice (current owner brief)

The current task focuses on the playable brook, bridge and western slopes: clustered
Poisson-disc grass/weed cover, irregular soil and small relief, stratified weathered
rock with talus, and water embedded in its bed with shallow colour, transparency,
flowing ripples and localized foam. Reuse the seven terrain materials and shared
native/browser presentation. The wider mining-settlement composition is outside
this slice. Physics Engine work proceeds separately; defer repeated MMORPG E2E
runs until that integration is ready.

The first ground pass uses deterministic 70 cm Poisson-disc roots masked by biome,
slope, water, paths and structures, with broad glades and smaller noise clusters.
Bent ribbon leaves and existing fern geometry share two meshes in the brook patch
(623 instances in the current preview). These are decorative and change no core
terrain, water or collision. The western outcrop skin now has small stratified
chips recessed up to 6 cm inside its original collision surface; its separate
western gameplay view is pending.

The brook now has depth-dependent muted colour, more transparency, small normal
ripples and narrow broken flow strokes. The browser's existing blended-shadow
cutoff uniform removes the opaque water silhouette without removing visible water;
the native equivalent is still pending. A failed material-alpha trial was reverted.

These actual game captures use the same third-person camera: eye `[0,3.8,40]`,
target `[0,0.9,32]`, noon, 800×533; the player reached the bridge through movement
commands. The browser reported no page errors. The placement-spacing check and
production browser/WASM build pass. These are progress images, not acceptance
of the full slice; denser cover, cliff refinement, native water matching, localized
foam, the wide overview and final traversal/clipping review remain in progress.

| Before | Ground and water progress |
| --- | --- |
| ![Before](images/greyhaven-brook-slice-before.png) | ![Progress](images/greyhaven-brook-slice-progress.png) |

### Owner screenshot feedback — follow during this slice or later

The owner requested recording these observations without interrupting the ongoing
visual work (2026-11-06):

- **Bridge:** the guardrails appear to float in the air. Anchor their posts and
  rail ends convincingly to the bridge deck and banks; check from gameplay height.
- **Brook:** show realistic flow, beyond the current moving ripple strokes. Water
  should respond visually to the course, shallows, banks and bridge supports.
- **Ground:** make the ground much less flat, with convincing local relief and
  erosion while retaining correct authoritative support and traversable approaches.
- **Paths:** replace the flat, regular path-strip appearance with more realistic
  tracks, irregular edges, worn surfaces and natural transitions into the ground.
- **Vegetation:** remove or replace the weird isolated patches of grass blades.
  Increasing the number of the same conspicuous clumps is not the desired result;
  vegetation should read as coherent natural ground cover.

These are recorded owner observations, not completed fixes. Apply them at the
appropriate point in the visual pass; keep sharing actual gameplay screenshots.

### Rail attachment and western bank follow-through

The bridge's rail posts were 30 cm outside the deck edge, ending above its support
beams. The authored art now extends the posts down onto five transverse timber
crossbearers beneath the deck. The procedural fallback has the same attachments;
walkable deck and rail collision are unchanged. The existing bundle still has
20 material primitives.

The conspicuous new ribbon-grass patches are removed from the brook slice following
owner feedback; existing fern patches remain. The live Blender preview reflects
that removal. Soil/grit breakup uses the existing mud and gravel masks, and low,
partly buried rock chips gather on supported ground at the western cliff foot.
These changes and the weathered rock skin remain presentation-only. The browser
production build passes; no broad E2E or physics-engine work was undertaken for
this pass. Ground relief, path shaping, realistic flow and native shadow matching
remain unfinished.

![Current western stream corridor](images/greyhaven-western-bank-progress.png)

The current browser capture reports no page errors and shows the reduced blade
clumps, soil breakup and translucent brook approaching the western gate. It is an
environment camera, not evidence of a completed western-bank traversal: the direct
walk route stopped by an existing obstacle near `[-9.4,28.65]` m. Final traversal
and clipping acceptance remain pending. The paths and terrain still need the
larger shape/refinement pass requested in the feedback.

### Western brook mill (owner correction)

The owner identified that the brook entered through an ordinary road gate. That
western opening now belongs to a small north-bank watermill built into the
palisade: rubble foundation, timber storey, a long slate roof over the wheel bay,
open-spoked undershot wheel, loading door and shuttered windows. The north wall
joins the mill body; the southern pier joins the remaining palisade. A narrow stone
bank crossing preserves the western route beside the water. The western guard
moves out of the new building to watch that crossing.

The mill is authored in `content/greyhaven/authoring/fortifications.py` and exports
through the existing settlement glTF/manifest. Seven new stable collision IDs
65121–65127 represent its building, roof, wheel envelope, bank crossing and sloped approaches;
65022 remains the passage header. Collision detail stays separate from the visual
spokes, paddles, framing and dressings. The wheel is static in this first pass;
rotation and localized water spray remain unfinished.

The focused mill check validates final content, clear water below the wheel,
capsule clearance along the bank crossing and solid support, on both existing
physics backends. The browser/WASM production build and game view are used for
visual confirmation, without a broad E2E run. Shared conventions resolved at
sourceRevision `625cb04ca568aebc8d45c90033e107a05e9bd2a0`.

The accompanying ground pass adds three low authored rises in `landscape.json`,
sampled into core terrain with smooth radial falloff and road clearance. Path
wear is narrower and has irregular edges and patchy soil transitions in shared
presentation. The focused relief check confirms bridge/main-path levels remain
unchanged; this is still an early ground-shape pass, not the completed landscape.

![Western mill in the running game](images/greyhaven-western-watermill-progress.png)

Game capture: noon, eye `[-23,4.8,28]`, target `[-32,2,19.8]`, 800×533.
All seven terrain textures loaded and the browser reported no page errors. This
is an environment view; the earlier blocked player route is not presented as a
completed walk through the mill. The focused collision query proves the crossing's
clearance/support separately. Ground/path relief and the rest of the visual slice
still need further refinement and final gameplay traversal.

### Brook current and shallow-bed pass

Quiet reaches now carry thin, subdued streaks along the current, with a faster
centre and slower margin, using the existing shared `Motion::Flow`. Broken foam
arcs are localized to the waterfall's plunge and the mill wheel's downstream
water. The opaque-looking filled plunge-foam disc is removed. New partly buried
bed gravel joins the existing rock-projected shingle batch. No water simulation,
renderer or collision authority is added.

The focused presentation check confirms both foam sites exist and samples the
animated geometry through its motion cycle: streaks face upward and stay over wet
ground. Native material roughness/metalness now matches the browser's translucent
surface response; native suppression of the water's opaque shadow still requires
the rendering provider's missing shadow-alpha setting.

The direct game walk reached the brook's western bend after leaving the bridge
via its ramp (its rails correctly prevent a sideways exit). It exposed a raised
edge where the mill towpath met the lower bank. The authored mill now has tapered
stone approaches from the village side and western bank. The western apron stops
before the downstream brook bend, preserving the water channel.

The corrected in-game route passed: spawn → bridge south landing → bridge →
north landing → brook centreline at `[-6,32.5]`, `[-17,31]`, `[-28,24.5]` m →
village-side mill apron → passage at `[-34,21.35]` → western bank at
`[-34,24.5]`, then the complete reverse route back to the bridge. Each waypoint
asserted arrival within 25 cm through real movement commands; no jump or teleport
was used. This confirms the mill approaches beyond the earlier clearance sweep.
The focused current/foam check, final-content mill check, native client compilation
and production browser/WASM build pass. No physics backend changes were made.

![Brook after the verified mill-and-back walk](images/greyhaven-brook-current-bed-progress.png)

This capture uses the original comparison camera (`[0,3.8,40]` toward `[0,0.9,32]`,
noon, 800×533) after the verified return walk; the player stands at `[0,31.91]` m.
The browser reported no page errors and loaded all seven ground materials. The
lower current glints and attached bridge rails are visible. It also makes the
remaining flat ground, coarse path edges and distant cliff repetition clear;
those still need the stronger landscape/cover pass before this slice is complete.

### Short turf and western rock spurs

The old tall, isolated blade patches are removed from both the settlement glTF
and the brook's legacy tuft presentation. Their replacement is short turf with
40 curved blades distributed across each patch, rather than converging at one
root. Deterministic Poisson-disc roots, noise clusters, small glades and muted
colour variation remain shared by native/browser. Actual channel footprints,
path verges, structures and slope/crease masks keep the cover off water and hard
surfaces. Short turf can grow in the flat settlement grass areas; the former
blanket spawn-plaza exclusion and five-metre brook cut exclusion no longer leave
those decorative areas bare. Authoritative spawn support and movement are unchanged.

Each turf instance tilts onto the sampled ground plane; patches crossing a sharp
crease are omitted. The focused root-support check confirms grounded roots, dry
water boundaries and actual cover in the settlement. The current game export has
1,142 turf instances and 129 ferns in this slice, using two shared meshes. The
saved live Blender scene uses these same exported instances. These counts describe
this content, not a new budget or gate.

Three new brook-facing rock spurs have projecting bedding ledges and smaller
talus companions (stable collision IDs 65128–65136). The existing Blender authoring
script exports their coarse immutable collision meshes; shared presentation adds
the face-aligned rock PBR and continuous bedding/patina colour. A game view exposed
an overly regular triangular recess pattern; removing that fan displacement keeps
the larger authored fractures legible without making the faces look crumpled.
The architecture bundle loses the old tufts and drops from 20 to 17 material groups.

The existing content/mill clearance check passes with the new rocks. Actual movement
also reaches the western slope at `[-36,39.83]` m, via the bridge, brook, mill crossing
and western bank, without jumping or teleporting. The production browser build passes.

A focused invocation of the existing browser profiler sampled bridge and western
art views at 800×533 on an RTX 3060 Ti. The western view measured 61.5 FPS, median
CPU 12.9 ms and GPU 11.13 ms; the short bridge window had median CPU 15.2 ms/GPU
11.14 ms and large frame outliers. These are checkpoint observations, not a
before/after speed claim; there is no comparable baseline. The samples precede
removing the redundant rock fan triangles. The report is
`artifacts/profile/greyhaven-brook-quality.json`; no performance gate was added.

![Western slope after turf and rock refinement](images/greyhaven-western-turf-rock-progress.png)

The corrected game view uses eye `[-29,4.2,47]`, target `[-44,3.7,36]`, noon,
800×533, with the player having walked to `[-36,39.83]` m. The browser reports no
page errors and all seven terrain textures are loaded. The rock faces no longer
carry the triangular fan recesses. Further path/terrain finishing, the native
water shadow, matching final bridge view, wide overview and PR integration remain.

### Native water-shadow integration

The native client now sets the existing blended shadow alpha cutoff to 1.0 for
procedural materials, matching the browser's cutoff. Water/foam retains its
visible blending and received lighting/shadows without casting an opaque
silhouette. Opaque modes ignore this setting; imported glTF keeps its existing
material path.

The rendering provider exposes that existing uniform through a single material
setting in [render-engine #63](https://github.com/moritzbrantner/render-engine/pull/63)
(fixes [#62](https://github.com/moritzbrantner/render-engine/issues/62)). Its focused
headless render check proves both shadow removal and visible blue blended water;
the existing sun-shadow test also passes. No shader or render pass was added.
The game pins `bd4708dd86d247314ea0d28950cfd2b0c3d0eac6`; native client
`cargo check -p mmorpg-client --locked` passes. A native in-game screenshot has not
been captured. The earlier notes about the missing provider setting are superseded
by this integration; upstream CI/merge status remains visible on that PR.
The relocated lake also displaced one old boar clearing. Spawn 125 now stands on dry
woodland at (-109, -23) m, retaining its identity and the six-boar population. Unit-content
checks include all twelve new residents and use capsule support on the actual terrain
triangles, including the brook's below-floor bed. Named-area rectangles remain labels;
the lake footprint and playable boundary govern the woodland wander-clearance check.

The final route check exposed a rock spur interfering with the Wolfrun Climb's
upper cutting. Its final shape now fits between that climb's lower and upper lanes;
the existing walk into the woods passes. Four existing timed journeys now cross
the mill's bank path instead of walking into its wheel: wolf hunt, Warden guard,
class abilities and corpse-loot reconnect. All four pass with deterministic
replays and refreshed outputs. The ability-cost (15 rage), two-point rage-decay
boundary, stale-death, duplicate-loot and reconnect assertions remain intact;
the recorded death identity/position and resource samples follow the shifted trip.
Scenery and browser-export fingerprints are refreshed through their existing
focused golden checks. No gameplay or physics rules were changed for these routes.

The rendering provider fix is now merged with its engine and oracle CI green.
PR #644's latest integration commits are preserved; auto-merge is disabled so the
visual slice can be reviewed before merging.

Path wear in the brook slice also separates into subtle paired cart tracks, with
lighter wear between them and irregular verges. It uses the existing path material
and weights; crossing tracks combine into the more heavily worn junctions. Ground
support and the movement corridor remain core-owned.

### Integration cost and route alignment

The Wolfrun Trail's guide follows the owner's supported mill bank crossing and western
stone apron, rather than the former wall-blocked gate. The guide also feeds path wear and
decorative cover clearance. The owner's updated wolf journey preserves its existing parity
allowance. Engine issue #508 independently retains the original exact towpath-edge regression;
this route adoption does not establish that the engine defect is fixed.

The saved brook quality pass grows the existing static export from 485,864 to approximately 527,000
vertices: refined basin rock surfaces add 21,114, nine new western rock surfaces 15,435,
bank shingle 1,884, one shared turf mesh 560, and other scenery a net 1,828. Exact geometry
aliases decline from 158 to 124; the increase is authored surface detail rather than new
repeated-buffer growth (the measured quality pass has 3,722 nodes). This records adopted content cost, not a timing claim.
The frozen accepted/selected Outpost grass placements remain unchanged; their context hash
and the rendered scenery fingerprints reflect the saved scene and corrected route guide.

## Outpost atmosphere (#1299)

The [owner's woodland-frontier brief](https://github.com/moenarch-games/mmorpg/issues/1298)
starts here with the market lane, western brook mill and Wolfrun Climb. The settlement
reads as a small inhabited place under the keep. Follow its lamps toward the mill and
leave the last warm pools for deeper greens, cooler shade and layers of conifers.
The existing roads, crossing, guard posts and approaches define the route.

| What to tune | Where it lives |
| --- | --- |
| Boundary | [Shared lighting](../crates/mmorpg-presentation/src/lighting.rs) centers the grade at X = −22 m, Z = 18 m. It applies fully within 70 m and blends back into the Vale by 135 m. The projected player's position anchors the blend. Native and WebGPU use the same scene frame. WebGL binds the same light and fog values from WASM. |
| Day | The full grade scales high direct sun to 65% and cools it with linear RGB (0.83, 0.94, 1). Sky fill rises from 0.65 to 0.9 and a cooler ground fill keeps shadow detail. |
| Night | Full-strength moonlight is 2.8 lux with blue-green tint, 0.32 cd/m² of ambient fill and a 0.3 EV lift in exposure. The existing zone day clock keeps its sun path and twilight. |
| Distance | Aerial visibility blends from 6,000 m to 1,250 m, with a muted teal-gray mist by day and a deeper blue-green at night. This is the 5% contrast distance. The immediate road and melee range retain their contrast. |
| Habitation | [Shared lights](../crates/mmorpg-presentation/src/lights.rs) tune the existing Outpost lamps to 1,120 lm, with pools that fade within 10 m. [Outpost kit dressing](../crates/mmorpg-presentation/src/outpost_kit.rs) gives five selected panes a low amber emission under the existing mullions. The surrounding windows and lanes provide darker breaks. |
| Woodland and banks | The existing Wolfrun conifers and undergrowth, basin scrub, brook reeds and bank stones supply changes in scale and clustered cover. Reuse Greyhaven Nature, the approved ground cover, the authored watermill, palisade and keep, and the Outpost building and settlement-prop kits. |
| Art direction (#1737) | The Outpost in [the look](ART_DIRECTION.md#areas-in-the-look), over this grade: a thin hearth haze inside the palisade, mist in the brook's channel and a low cap where it comes in by the west gate ([mist](../content/greyhaven/mist.json)); dust in the market square and at the crossroads, butterflies over the yards' flowers and fireflies along the brook ([ambient life](../content/greyhaven/ambient-life.json)); sparrows, a crow and two hens; lush grass, ferns and flower drifts at the walls' feet, the yards and the banks with the lanes bare ([ground](../content/greyhaven/authoring/outpost_ground.py)). [Review and frame times](reviews/outpost-style/README.md). |

Sun and moon radiance use 17 grades across the outer fade. Render-engine can
reuse its filtered sky lighting between those steps while the fog, fill and
exposure continue to blend smoothly. Changing the hour turns the lights and
lets the atmosphere filter them, with the regional radiance held at its grade.

For the in-game reference, enter Greyhaven with the default Warden and keep the normal
shoulder camera. Start at X = −15.5 m, Z = 12.5 m. The market lane reaches (−15.6, 21.4)
and turns west along the brook to (−28, 21.4). Cross at (−34, 21.5), follow the bank through
(−34.1, 24.4) and (−41.9, 24.4), then take the switchback through (−42, −16.7),
(−53.8, −16.6) and (−53.9, 17.2) to the woodland road near (−70, 17.1).
The reference captures use the existing debug presentation clock at noon and midnight
and the browser review scripts' frame settling and player-camera capture. The walk
sends ordinary movement commands to the local zone host.

The matched views stop at X = −15.59 m, Z = 20.90 m, facing +Z with the default
third-person zoom. Chromium rendered the production WebGL build at high quality
with a 1440 × 900 viewport on an RTX 3060 Ti (ANGLE EGL). In a local world opened
with `?debug&quality=high`, `window.__valeDebug.setPresentationTime(0)` gives
noon and `setPresentationTime(600)` gives midnight. This overrides the displayed
hour while the zone continues to run its ordinary clock, so the two views show
the light change independently of the NPCs' scheduled night behaviour.

| Market lane at noon | Market lane at midnight |
| --- | --- |
| ![The cool daylight market lane as seen from the Warden's shoulder](reviews/outpost-atmosphere/settlement-day.jpg) | ![The same lane after dark, with amber windows and a lit lantern](reviews/outpost-atmosphere/settlement-night.jpg) |

Both walks reached (−69.53, 17.09) m with the player on the woodland road.
The mill and woods captures and the movement log are available locally under
`artifacts/outpost-atmosphere/webgl2/`. For a repeat capture at the mill,
stop before the crossing and turn the follow camera west (heading 4.65 rad).
At the woodland stop turn west into the trees (4.75 rad). The route run covers
traversal and visual readability in the local client. The shared convention
source revision was `d3f519264c4de4f086d19a1c704de47fba37c5a4`.
