"""A painted coat for a Greyhaven animal that keeps its mesh, rig and clips (asset-tooling#1324, its docs/kit-standard.md#creatures-and-characters).

The declared input ``source`` is the animal as ``wildlife.py`` builds it uncoated, in flat materials. This
recipe welds its split vertices, paints a dense copy (``COATS``: the coat, the baked light, the markings by mask) and bakes
that onto the same triangles with the shared skinned bake (``skinned_bake.py``, the declared Python input ``bake``): one
material, one unique atlas, a base-colour map, a tangent-space normal map and a packed occlusion, roughness and metallic
map, with MikkTSpace tangents in the file. Another animal is another entry in ``COATS``.

The proof on the doe is a review build only (kits/wildlife-coat.ts): the release has the coat of ``wildlife_sculpts.py``.
"""
import bmesh
import bpy
import numpy as np
from mathutils import noise


def validate(p, inputs):
    if type(p) is not dict or set(p) != {"schemaVersion", "animal", "textureSize", "bakeSamples"} or p["schemaVersion"] != 1 or p["animal"] not in COATS:
        raise ValueError(f"wildlife_coat takes schemaVersion 1, textureSize, bakeSamples and an animal of {sorted(COATS)}")
    if set(inputs) != {"source", "bake"}:
        raise ValueError("wildlife_coat takes exactly the inputs source and bake")


# ---------------------------------------------------------------- coats

def doe_coat(tools, obj, region, flow, seed):
    """A red deer hind in summer coat: red-brown, darker along the spine and down the legs, paling to a cream belly, throat
    and rump. ``region(name)`` is how much a vertex belongs to the source's material ``name``. The head faces -Y."""
    mix, srgb, step = tools["mix"], tools["srgb"], tools["smoothstep"]
    co = tools["coords"](obj)
    hard = np.clip(sum(region(name) for name in ("Hooves", "Eye_Lighter", "Eye_Black", "Eye_White")), 0, 1)
    # Clumps of the coat about 4 cm wide, and finer locks in them, for the normal map and a little of the colour.
    clumps = tools["strands"](co, flow, 0.04, 0.13, seed)
    locks = tools["strands"](co, flow, 0.016, 0.06, seed + 7)
    tools["displace"](obj, (0.006 * clumps + 0.0022 * locks) * (1 - hard))
    openness = tools["occlusion"](obj, 0.25, 32)
    up = tools["normals"](obj)[:, 2]
    x, y, z = np.abs(co[:, 0]), co[:, 1], co[:, 2]
    # The flat coat with the light baked in,
    coat = np.tile(srgb("#a4683c"), (len(co), 1)) * tools["baked_light"](obj, openness)
    # then the pattern.
    trunk = step(0.62, 0.74, z)
    coat = mix(coat, srgb("#5a3722"), 0.7 * step(0.3, 0.95, up) * step(0.1, 0.02, x) * trunk)
    coat = mix(coat, srgb("#74492c"), 0.35 * step(0.1, 0.8, up) * trunk)
    coat = mix(coat, srgb("#dcc6a0"), 0.8 * step(-0.2, -0.75, up) * step(0.55, 0.68, z))
    coat = mix(coat, srgb("#5f4029"), 0.6 * step(0.5, 0.12, z))
    coat = mix(coat, srgb("#dcc6a0"), 0.85 * region("Main_Light"))
    coat = mix(coat, srgb("#33241a"), 0.9 * region("Main_Dark"))
    coat = coat * (1 + 0.45 * clumps + 0.2 * locks)[:, None]
    for name, colour in (("Hooves", "#1d1713"), ("Eye_Lighter", "#3a2213"), ("Eye_Black", "#060504"), ("Eye_White", "#e8e2d6")):
        coat = mix(coat, srgb(colour), region(name))
    eyes = np.clip(region("Eye_Lighter") + region("Eye_Black"), 0, 1)
    tools["paint"](obj, coat, 0.88 - 0.5 * eyes - 0.2 * region("Hooves"), ao=False, openness=openness)


# Per animal: its coat, noise seed and how often its triangles are split for the source.
COATS = {"doe": (doe_coat, 9684, 3)}


# ---------------------------------------------------------------- the bake

def point_weights(obj):
    """Bone name to per-vertex weight."""
    out = {group.name: np.zeros(len(obj.data.vertices)) for group in obj.vertex_groups}
    names = [group.name for group in obj.vertex_groups]
    for vertex in obj.data.vertices:
        for group in vertex.groups:
            out[names[group.group]][vertex.index] = group.weight
    return {name: weight for name, weight in out.items() if weight.any()}


def wear(tools, obj, armature, animal, size, samples):
    """Paint and bake ``obj``'s coat onto its own triangles, in its rest pose and in metres."""
    coat, seed, splits = COATS[animal]
    to_world = obj.matrix_world.copy()
    mesh = obj.data
    mesh.transform(to_world)
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5)  # the glTF's split normals and seams
    bm.to_mesh(mesh)
    bm.free()
    names = [slot.material.name for slot in obj.material_slots]
    index = np.empty(len(mesh.polygons), dtype=np.int32)
    mesh.polygons.foreach_get("material_index", index)
    mesh.attributes.new("region", "INT", "FACE").data.foreach_set("value", index)
    mesh.polygons.foreach_set("material_index", np.zeros(len(index), dtype=np.int32))
    mesh.materials.clear()
    while mesh.uv_layers:
        mesh.uv_layers.remove(mesh.uv_layers[0])
    low = bpy.data.objects.new(f"{animal}.low", mesh)  # the vertex groups are the mesh's
    bpy.context.scene.collection.objects.link(low)

    def detail(high):
        tag = np.empty(len(high.data.polygons), dtype=np.int32)
        high.data.attributes["region"].data.foreach_get("value", tag)
        share = np.zeros((len(high.data.vertices), len(names)))
        for polygon, t in zip(high.data.polygons, tag):
            for v in polygon.vertices:
                share[v, t] += 1
        share /= share.sum(1, keepdims=True)
        flow = tools["bone_flow"](armature, point_weights(high))
        coat(tools, high, lambda name: share[:, names.index(name)], flow, seed)

    part = tools["modelled_part"](animal, low, "smooth", splits, detail, rounded=0.75)
    part.sculpted = True  # the rounded source stands off the game mesh: bake with the whole cage
    tools["unwrap"]([low], 0.006)
    material = tools["bake"]([part], f"greyhaven.wild.{animal}", size, samples, 0.02, occlusion=True)
    material.use_backface_culling = True  # single-sided, like the source's materials
    bpy.data.objects.remove(part.high, do_unlink=True)
    low.data.attributes.remove(low.data.attributes["region"])
    bpy.data.objects.remove(low)
    mesh.transform(to_world.inverted())
    tools["limit_weights"](obj)
    return material


def generate(output_path, arguments, inputs):
    validate(arguments, inputs)
    tools = inputs.load_source("bake")
    animal = arguments["animal"]
    noise.seed_set(1)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.render.fps = 24
    bpy.ops.import_scene.gltf(filepath=inputs["source"])
    armature = next(obj for obj in bpy.data.objects if obj.type == "ARMATURE")
    skinned = [obj for obj in bpy.data.objects if obj.type == "MESH" and obj.find_armature() == armature]
    if len(skinned) != 1:
        raise ValueError(f"{animal}: the coat takes one skinned mesh, not {len(skinned)}")
    obj = skinned[0]
    armature.data.pose_position = "REST"
    bpy.context.view_layer.update()
    material = wear(tools, obj, armature, animal, arguments["textureSize"], arguments["bakeSamples"])
    armature.data.pose_position = "POSE"
    root = armature
    while root.parent:
        root = root.parent
    bpy.ops.object.select_all(action="DESELECT")
    for item in (root, *root.children_recursive):
        if item.type != "MESH" or item == obj:
            item.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True,
        export_yup=True, export_texcoords=True, export_normals=True, export_tangents=True,
        export_animations=True, export_animation_mode="ACTIONS", export_force_sampling=True, export_frame_step=1,
        export_optimize_animation_size=False, export_optimize_animation_keep_anim_armature=True,
        export_skins=True, export_morph=False, export_cameras=False, export_lights=False, export_extras=False)
    return {"recipe": "wildlife-coat-v1", "animal": animal, "root": root.name, "joints": len(armature.data.bones), "material": material.name,
            "triangles": sum(len(p.vertices) - 2 for p in obj.data.polygons), "textureSize": arguments["textureSize"]}
