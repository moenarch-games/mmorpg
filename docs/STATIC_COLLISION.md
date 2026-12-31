# Authored static collision

`mmorpg-core::StaticMesh` stores a stable static collider ID, a translation,
integer-centimetre vertices relative to that translation, and indexed triangles.
Game coordinates are X, Y-up, Z. Winding points out of solid rock. Use simplified,
closed surfaces for walls/slabs; do not export decorative render geometry or LODs.
Physics Engine's fixed triangle meshes resolve capsule movement, support, rays
and projectile/static shape queries, and its isolated response worlds resolve dynamic
debris and movable props against the same authored geometry (Atlas 2.1.i647). Rapier
remains only the `physics-ab` A/B oracle. No new local solver
or spatial index is used.

The first asset is
[`redbrand.json`](../crates/mmorpg-greyhaven/content/collision/redbrand.json), authored
in Blender 5.2.2. It replaces the existing public cave's wall/roof boxes, adds
floor slabs meeting the 11 m terrace and a 2.2 m elevated shelf with a sloping
approach. There is 2 m clearance below the shelf and 2.3 m above it. The entrance,
chambers, garrison and sealed deeper-dungeon threshold retain their existing roles.

The same path also carries the joined rock cover above the existing flooded Sunken Shrine in
`sunken-shore.json`. It retains roof IDs 580–596 and the tunnel/air-room clearance; under
Stillwater its top is the bed of the lake's western shelf, rising from 3 m under the shore at the
cave's mouth to the shore at the water's edge, with a low rib that stays under the water (#1343);
its Blender source is `content/greyhaven/authoring/sunken_shore.py`.

## World structures: one generator from the art

World structures collide as their art draws them, through one path (#683, owner decision
2026-11-29). **One generator**, `python3 content/greyhaven/authoring/collision.py` (after
`scripts/fetch-bundles.sh`), reads the art and writes the committed files here. The zone
only places them. Neither core nor any host links presentation, and the zone reads only the
committed output, so a new art release changes no collision until the generator is rerun and
its diff reviewed. Each mesh or part is one line, and each file's header names the
descriptor, bundle and art digests it came from.

- `kit-rooms.json` holds each [walk-in kit room](WALK_IN_BUILDINGS.md) as one
  placed mesh. The descriptor supplies its floor, walls, lintel and furniture.
  A convex hull of the separate roof closes the room above the doorway.
- `greyhaven-dressing.json`: each world dressing placement (`content/greyhaven/dressing/*.json`)
  that names a `collider` collides as its kit asset's `collisionMesh` (or its solid
  `collisionProxies` boxes), scaled and turned by the placement. The asset meshes are closed
  and outward wound and leave the apron and rubble out, so characters walk onto them. A solid
  box named `ramp…` is the wedge inside it, rising toward the asset's origin along the axis it
  is offset on: the footbridge's sloped ends, the hen coop's ramp. A flight's `tread…` boxes
  (the masonry kit's steps) collide as they are, treads and risers: characters step up and down
  risers of up to 28 cm (#1640). The settlement props placed
  over a structure's box collide so too, scaled to it, and the box stays their placement: the
  farm and settlement wells, the standing stones and waystones, the settlements' barrels,
  crates and carts, the Vale's fixed signposts, barrels and carts, and the Delving Run
  footbridge (`crossings`), whose deck and sloped ends players walk. Placements that share a
  collider are one mesh at the first one's position: every field and settlement fence collides
  as the two-metre fence modules drawn along its box, low enough to hop and climbed as timber.
  The Sunken Shrine is the shrine kit's modules placed on its 4 m grid
  (`sunken-shrine.json`): its arch, broken walls, pillars, fallen blocks and altar, its cave's
  mouth, tunnel cells and air-pocket room, and the sealed vault's passage, room and end cell,
  each colliding as the kit's solid proxies under the authored rock cover.
- `outpost-buildings.json`: the Outpost kit's house, smithy and farmhouse compositions
  (`content/greyhaven/authoring/outpost-buildings.json`) as their modules' collision proxies in
  the composition's frame: walls round the doorway, corner posts, triangular gables, the roof's
  pitched prisms, the chimney and the door leaf. Each part is marked as inside the footprint,
  outside it or the door. `greyhaven_vale::kit_buildings` places them at every building's
  frame:
  - a walk-in cottage or farmhouse is one mesh per module with its door left out
    (`ids::COTTAGE_MODULES`);
  - a closed Outpost house, a layout house or the smithy is one mesh with the house's own ID
    for its footprint and shut door, plus its corner posts, chimney and verges
    (`ids::OUTPOST_HOUSE_PARTS`).

  The layout moves and copies the houses' boxes, and its compile places their collision where
  they end up.
- `settlement-props.json`: each `settlement.props` asset's solid proxies, one closed part each
  in its own frame (a rug's paper-thin one has none: it is walked over). Core places them
  where its own content stands the props (`greyhaven_vale::settlement_props`), one collider per
  part with the IDs the props always had:
  - the villages' clutter and trades (`village_props`), the well windlass over the well's curb;
  - the market square (`market`), turned exactly, following house 106 where the layout puts it;
  - the walk-in cottages' and farmhouses' furniture (`cottages`);
  - the Outpost layout's lamps and signposts (`dressing::Piece::kit_mesh`), where the layout
    stands them, under their dressing's lantern posts and signposts.
- `structures.json`: every structure no kit declares collision for collides as the convex hulls
  of the objects it draws (`greyhaven_vale::structures`):
  - The authored fort bundle (`web/public/authored/greyhaven-fort`, from `fortifications.py`)
    draws the Outpost's keep, palisade, towers and gates, Millbrook's barn and windmill, the
    brook mill, the Hollow camp and the village brook's timber crossing (its deck, sloped
    approaches and abutments as 680, each side's posts and rails as 681 and 682), one entry per
    piece with four levels of detail (#1742). The generator reads every piece's full level
    (`default`; the coarser levels never collide), splits the art into its separate objects and
    hulls each one. Each object goes to the body
    whose region in `content/greyhaven/fort-bodies.json` holds it, which keeps the bodies' IDs.
  - The procedural models (keeps and towers, barns, windmills, wells, tents, campfires,
    palisades, gate posts, gravestones, ruins, the mine entrances, the Lakeshore dock, the
    mill's loading dock, the brook culvert's stones and the ramps) and the rock faces drawn
    round a placed cliff (the Delving Workings' rock) are hulled from the parts presentation
    draws as final art. `mmorpg-presentation`'s `export-structure-parts` example records them,
    and the generator runs it. Trim (doors, windows, banners, mouldings, a ramp's plank veneer)
    is drawn but adds no collision, and a tower leaves a crenel where its ladder or rope tops
    out. A ramp is one hull of its stone wedge, walked up where it is shallow enough (the mill's
    cart ramp and the Lakeshore dock's plank step) and not where it is steep (the mill's chute):
    `greyhaven_vale::ramps` are only its placements, and Greyhaven has no ramp bodies. A dock's
    planks are its deck and its mooring posts stand above them; the loading dock's deck stands
    where the art draws it on the terrain, a few centimetres under its ramps' tops.
  - The structures whose art is kit pieces presentation places collide as those pieces'
    declared collision at their frames: the ladders and ropes as the climbing kit's sections
    (`climbing::aids`), and the village brook's sink rock as the limestone over the drain
    (`river::sink_parts`). A climbing aid is held as one: the hull of all its pieces' solid and
    climbable proxies, a rope's anchor beam with its rope, up to where a ladder cap's
    `topOut.parapetTop` says the climb tops out. A rope's lowest section sinks into the ground,
    as a ladder's does, and its anchor's beam tops out level with the face's top, so a climber
    holds it from the ground and pulls over its beam onto the top.
  - The walk-in inn's and Elden's house's roofs are one hull each of their bundles' `roof` and
    ceiling-board entries, in the building's frame (`roofs`). They are solid from the ceiling
    up to the ridge and out to the eaves, so nobody jumps up through them. Their walls and
    furniture are their descriptors' collision boxes (`colliders` tagged `wall` or
    `furniture`), one part each with the IDs they had (`inn::meshes`,
    `marshal_house::meshes`); the doorway stays open, and the zone's door swings the
    descriptor's door leaf (`door.closed` and `door.open`, `structures::walk_in_door`).

  Paper-thin decals (under 3 cm) do not collide. Neither does a post, beam or jamb under 25 cm
  thick on the face of a 1 m mass: whoever walks along a timber-framed wall slides along it.

Each such structure's old box survives only as its **placement**
(`greyhaven_vale::structure_footprints`, `greyhaven_vale::placements`): the footprint scenery
draws the model at, levels the ground under and keeps scatter off. It is never a collider. The
zone's colliders hold the generated meshes' conservative bounds, and the physics adapter
collides with their triangles. Scenery leaves the kit buildings' and procedural structures'
meshes out of its drawn collision surfaces; the fort's stay as its fallback while its bundle
is not drawn.

**Climbability is the art's property** in the same data: rock, timber, ladder, rope or sheer,
sheer by default.

- A kit asset that declares a climbing grip (`climb.grip`, or a `ladder` proxy) climbs so.
- `content/greyhaven/authoring/asset-grips.json` names the grips of assets whose descriptors do
  not declare one yet: the settlement props' fence is timber.
- A dressing placement's `grip` overrides both.

A climbing collider carries its grip on its generated mesh: in `greyhaven-dressing.json` (the
crags, the fences, the Greyfang lookout's ladder) and in `structures.json` (the ladders and
ropes, by their climbing kit pieces' grip). `greyhaven_vale::climbing()` lists no collider IDs.
It reads these grips, the authored rock's (`cave`, `basin_rim`) and the Vale's rough rocks.
Buildings, towers and palisades are sheer. A palisade collides as its pointed stakes, so its
top offers no ledge to mantle onto and stands beyond a jump.

**No perching on a stake's point.** A capsule resting on one stake's apex touches it at a single
point whose contact normal is vertical. physics-engine's character move judges support by the
touched mesh feature, not only the contact normal: some face at the touched point must face up
within the slope limit (physics-engine #603), so a stake's point is no ground and the body slides
off. The zone's own support cast (`physics/engine.rs`, `support_hit`, behind `grounded` for
placed or restored bodies) applies the same test through `World::walkable_support`, so a body placed or restored on a stake's point is not grounded either (`sim-foundation`'s `a_body_placed_on_a_stake_tip_is_not_grounded`). Nobody
climbs or mantles onto a palisade either (`climbing::nobody_walks_along_the_outpost_palisade`).

**No world structure is hand-written** any more (#683): every one collides as the generator
writes it from its art. What core still defines as boxes is nature, whose art the nature and
limestone kits compose over the boxes rather than the other way round: the trees, the Stillwater
shore rocks and Hollowpine boulders, the loose rocks and the region's rock-field boulders. Doors,
the mill hoist and the destructible structure pieces are gameplay bodies that move or break.

`cave::collision_meshes()` embeds the JSON at compile time; `base_definition()`
adds it through `ZoneDefinition::with_static_meshes()`. Outpost layout compilation
preserves those meshes. Validation rejects duplicate/overlapping IDs, invalid
indices, degenerate triangles, out-of-range coordinates and occupied spawn slots.
Conservative bounds support existing content placement and nearby-body selection;
the physics adapter uses the triangles, not their bounding boxes. Placement checks
are deliberately conservative: split large hollow assets into smaller wall/floor
sections rather than using a chamber-sized bounding box around spawn positions.

The content hash includes all mesh geometry in ID order, so edits invalidate old
checkpoints automatically. Recovery and world cloning rebuild the same fixed
backend shapes from immutable content. No snapshot/wire layout changes, protocol ID
change, runtime filesystem access or Blender dependency are needed. Native and WASM
load the same geometry. Both backends consume the authored meshes and hulls
directly; the A/B harness checks primitive boxes separately from authored-shape
contact tests.

## Blender editing

Use a separate collection of low-detail meshes. Give each object an integer custom
property `collider_id` from a free static ID range. Blender coordinates are metres,
Z-up: `(game X, game Y, game Z) = (Blender X, Blender Z, -Blender Y) × 100`.
Export evaluated, triangulated geometry with transforms baked and rounded to whole
centimetres. Recalculate outward normals; discard decorative detail. This example
can be run from Blender's Python console to export a collection (set `output` to a
candidate file, then review it before replacing the committed JSON):

```python
import bpy, json
from pathlib import Path
collection = bpy.data.collections['MMORPG Redbrand Collision 639']
output = Path('/tmp/redbrand-collision.json')
meshes = []
for obj in sorted(collection.objects, key=lambda obj: obj['collider_id']):
    evaluated = obj.evaluated_get(bpy.context.evaluated_depsgraph_get())
    data = evaluated.to_mesh()
    try:
        data.calc_loop_triangles()
        vertices = []
        for vertex in data.vertices:
            p = evaluated.matrix_world @ vertex.co
            vertices.append([round(p.x * 100), round(p.z * 100) - 1100, round(-p.y * 100)])
        triangles = [list(t.vertices) for t in data.loop_triangles]
        if evaluated.matrix_world.determinant() < 0:
            triangles = [[a, c, b] for a, b, c in triangles]
        meshes.append(dict(id=int(obj['collider_id']), position=[0, 1100, 0],
                           vertices=vertices, triangles=triangles))
    finally:
        evaluated.to_mesh_clear()
output.write_text('[\n' + ',\n'.join('  ' + json.dumps(m) for m in meshes) + '\n]\n')
```

The `.blend` is disposable authoring state, consistent with the existing
[layout editor](WORLD_LAYOUT_EDITOR.md); committed JSON is the runtime source.
Run `cargo test -p mmorpg-core --test world --locked authored_collision::` after changes.
A detailed visual cave asset can be authored independently through asset-tooling;
the [beta environment pass](REDBRAND_ENVIRONMENT.md) maps the existing PBR rock
material onto the authored wall profiles and shelf in both clients; roof cutaway
presentation remains independent. Visual terrain tiles/LOD never load,
unload, replace or choose collision geometry.

## Extension and streaming

Other caves, cliff overhangs and stacked chambers can supply additional JSON
meshes with stable IDs and translations via the same definition API. A region
JSON compiler can emit this representation directly. Split assets by meaningful
static sections; include accessible approaches, floor seams and overhead clearance.
For floors below surrounding terrain, author the corresponding terrain opening
as well: this slice keeps the cave floor flush with the terrace and does not add
heightfield holes or remove the zone's floor half-space.

Everything is loaded with the zone today. Subsequent collision streaming needs a
separate authoritative region-residency contract, deterministic load/unload and
checkpoint reconstruction, safe seam overlap and rules preventing movement into
unavailable geometry. It must remain independent of the client's near/far visual
terrain tiles. No collision streaming, underground generation or navigation mesh
is implemented here.
