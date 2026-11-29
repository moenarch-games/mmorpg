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
[`redbrand.json`](../crates/mmorpg-core/content/collision/redbrand.json), authored
in Blender 5.2.2. It replaces the existing public cave's wall/roof boxes, adds
floor slabs meeting the 11 m terrace and a 2.2 m elevated shelf with a sloping
approach. There is 2 m clearance below the shelf and 2.3 m above it. The entrance,
chambers, garrison and sealed deeper-dungeon threshold retain their existing roles.

The same path also carries Greyhaven's simplified architecture and bank outcrops in
`greyhaven-fort.json`, and the joined rock cover above the existing flooded Sunken Shrine
in `sunken-shore.json`. The latter retains roof IDs 580–596 and the tunnel/air-room clearance;
its Blender source is `content/greyhaven/authoring/sunken_shore.py`.

`greyhaven-dressing.json` is generated, not hand-authored (#683): the world dressing's rocks
(`content/greyhaven/dressing/*.json`) collide as their kit asset's `collisionMesh` scaled
and turned by their placement. Rerun `python3 content/greyhaven/authoring/dressing_collision.py`
after `scripts/fetch-bundles.sh` when a placement or the art changes, and review the diff:
each mesh is one line, and the header names the descriptor and bundle digests it came from.
The zone only ever reads the committed file, so a new art release never changes collision
on its own. The asset meshes are closed and outward wound and leave the apron and rubble out,
so characters walk onto them.

`outpost-buildings.json` is generated the same way for the Outpost kit's buildings (#683, owner
decision 2026-11-29: structures collide as their models are drawn). `python3
content/greyhaven/authoring/building_collision.py` turns each module of the house, smithy and
farmhouse compositions (`content/greyhaven/authoring/outpost-buildings.json`) into the
composition's frame as its descriptor's collision proxies: walls round the doorway, corner posts,
triangular gables, the roof's pitched prisms, the chimney and the door leaf, each marked as inside
the footprint, outside it or the door. `greyhaven_vale::kit_buildings` places them at every
building's frame. A walk-in cottage or farmhouse is one mesh per module with its door left out
(`ids::COTTAGE_MODULES`); a closed Outpost house, a layout house or the smithy is one mesh with
the house's own ID for its footprint and shut door (so its bounds stay its footprint up to the
ridge) plus its corner posts, chimney and verges (`ids::OUTPOST_HOUSE_PARTS`). The layout moves
and copies the houses' boxes and its compile places their collision where they end up, and a
scenery test checks that every module the world dressing draws stands in the frame its collision
does. The kit draws these meshes, so scenery leaves them out of its drawn collision surfaces.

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
