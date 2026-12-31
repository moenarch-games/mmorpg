"""Greyhaven monsters (#971): the Mirefin Lurker, the Hill Ogre and the summoned skeleton, which mmorpg drew as its own
procedural stand-in figures.

Each monster is sculpted, painted and baked by this recipe, with no source model: its body is an implicit-surface sculpt
(``SCULPT``: metaball capsules, ellipsoids and carving elements over the joints of its rig, fused, voxel-remeshed and
displaced with seeded noise for skin, warts, scales and bone grain), painted per vertex with numpy masks (``PAINT``:
belly and back, markings, cavities, scars, rust) and baked by Cycles onto a decimated game mesh as one material per
monster: a base-colour atlas, a tangent-space normal map from the sculpt and a roughness/metallic map (and, for the
skeleton's eye-lights, an emissive map). The skeleton's bones are separate rigid pieces like a real skeleton's.

Every monster stands on one humanoid rig (``RIGS``) whose joints the sculpt is built around, the club and the sword on
a ``Weapon`` joint in the right hand with a ``WeaponTip`` at the striking end. The body is weighted by Blender's bone
heat, clothing by the nearest body weights and rigid parts (eyes, teeth, tusks, claws, the skeleton's bones, the
weapons) fully to one joint. Clips (``CLIPS``) are keyed poses over FK rotations, IK feet and IK weapon arms, sampled per
frame onto the joints; each attack's ``clip(..., contact=, strike=)`` names the frame it lands and the joint that lands it.

Conventions (kits/greyhaven-monsters.md): metres, +Y up and the head toward +Z in glTF (Blender -Y), the origin at the
centre of the idle footprint on the ground, a root node ``greyhaven.monster.<monster>`` holding the armature and the one
skinned mesh. No randomness: every noise is seeded from ``SEEDS``.

The paint, the unwrap and the bake are the shared ones for skinned meshes: ``skinned_bake.py``, the declared Python input
``bake``.
"""
import math

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Quaternion, Vector, noise

FPS = 24
MONSTERS = ("mirefin-lurker", "hill-ogre", "skeleton")
SEEDS = {"mirefin-lurker": 9711, "hill-ogre": 9712, "skeleton": 9713}


# The tools of ``skinned_bake.py`` this recipe works with.
TOOLS = ("apply_modifier", "coords", "normals", "fractal", "cells", "smoothstep", "seg_distance", "curvature", "displace", "srgb", "mix", "paint",
         "high_material", "Part", "duplicate", "decimate", "modelled_part", "select_only", "join", "limit_weights", "unwrap", "bake")


def use_tools(tools):
    """Bind the shared skinned bake (its module dict) into this module."""
    globals().update({name: tools[name] for name in TOOLS})


def validate(p, inputs):
    keys = {"schemaVersion", "monster", "textureSize", "bakeSamples", "triangles"}
    if type(p) is not dict or set(p) != keys or p["schemaVersion"] != 1 or p["monster"] not in MONSTERS:
        raise ValueError(f"monsters takes {sorted(keys)} with schemaVersion 1 and a monster of {list(MONSTERS)}")
    if set(inputs) != {"bake"}:
        raise ValueError("monsters takes exactly the input bake (skinned_bake.py)")


# ---------------------------------------------------------------- sculpt elements
# Metaball fields: with stiffness s and threshold 0.6, a lone ball of radius R meets the surface at
# R * sqrt(1 - (0.6 / s) ** (1 / 3)); elements are given by their surface radius and converted here.
THRESHOLD = 0.6


def _reach(s):
    return math.sqrt(1 - (THRESHOLD / s) ** (1 / 3))


def V(p):
    return Vector(p)


def ball(c, r, s=2.0, neg=False):
    return {"type": "BALL", "co": V(c), "r": r, "s": s, "neg": neg}


def ellipsoid(c, axes, rot=(0, 0, 0), s=2.0, neg=False):
    return {"type": "ELLIPSOID", "co": V(c), "axes": V(axes), "rot": rot, "s": s, "neg": neg}


def capsule(a, b, r, s=2.0, neg=False):
    return {"type": "CAPSULE", "a": V(a), "b": V(b), "r": r, "s": s, "neg": neg}


def limb(points, radii, s=2.0):
    """Tapered limb: a capsule per segment, each with the mean of its end radii."""
    return [capsule(points[i], points[i + 1], (radii[i] + radii[i + 1]) / 2, s) for i in range(len(points) - 1)]


def mirror(elements):
    out = []
    for e in elements:
        m = dict(e)
        for k in ("co", "a", "b"):
            if k in m:
                m[k] = Vector((-m[k].x, m[k].y, m[k].z))
        if "rot" in m:
            m["rot"] = (m["rot"][0], -m["rot"][1], -m["rot"][2])
        out.append(m)
    return elements + out


def metaball_mesh(name, elements, resolution):
    data = bpy.data.metaballs.new(name)
    data.resolution = data.render_resolution = resolution
    data.threshold = THRESHOLD
    data.update_method = "FAST"
    for e in elements:
        k = _reach(e["s"])
        m = data.elements.new(type=e["type"])
        m.stiffness = e["s"]
        m.use_negative = e["neg"]
        if e["type"] == "BALL":
            m.co, m.radius = e["co"], e["r"] / k
        elif e["type"] == "ELLIPSOID":
            big = max(e["axes"])
            m.co, m.radius = e["co"], big / k
            m.size_x, m.size_y, m.size_z = (a / big for a in e["axes"])
            m.rotation = Euler_q(e["rot"])
        else:  # CAPSULE along local X, size_x the half length
            a, b = e["a"], e["b"]
            d = b - a
            m.co = (a + b) / 2
            m.radius = e["r"] / k
            m.size_x = max(d.length / 2, 1e-4)
            m.rotation = Vector((1, 0, 0)).rotation_difference(d.normalized()) if d.length > 1e-6 else Quaternion()
    obj = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(obj)
    depsgraph = bpy.context.evaluated_depsgraph_get()
    mesh = bpy.data.meshes.new_from_object(obj.evaluated_get(depsgraph))
    bpy.data.objects.remove(obj)
    bpy.data.metaballs.remove(data)
    out = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(out)
    return out


def Euler_q(rot):
    from mathutils import Euler
    return Euler(tuple(math.radians(a) for a in rot), "XYZ").to_quaternion()


def remesh(obj, voxel):
    return apply_modifier(obj, "REMESH", mode="VOXEL", voxel_size=voxel, adaptivity=0.0, use_smooth_shade=True)


def sculpted_part(name, elements, kind, voxel, triangles, detail=None, resolution=None, bone=None, weights=None):
    """A metaball sculpt fused by a voxel remesh, displaced and painted by ``detail(obj)``, and its decimated game
    mesh."""
    high = metaball_mesh(f"{name}_high", elements, resolution or voxel * 1.6)
    remesh(high, voxel)
    if detail:
        detail(high)
    for p in high.data.polygons:
        p.use_smooth = True
    low = decimate(duplicate(high, name), triangles)
    for p in low.data.polygons:
        p.use_smooth = True
    high.data.materials.append(high_material(f"{name}_bake", kind))
    return Part(name, high, low, kind, bone, weights, sculpted=True)


def mesh_object(name, bm):
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def tube(bm, points, radii, segments=8, cap=True, ovals=None):
    """A tube along ``points`` with a ring of ``segments`` at each, radius ``radii[i]`` (optionally an (rx, ry)
    oval); closed with a cone tip or flat cap."""
    rings = []
    for i, p in enumerate(points):
        p = V(p)
        d = (V(points[min(i + 1, len(points) - 1)]) - V(points[max(i - 1, 0)])).normalized()
        side = d.cross(Vector((0, 0, 1)))
        if side.length < 1e-4:
            side = d.cross(Vector((0, 1, 0)))
        side.normalize()
        up = side.cross(d).normalized()
        rx, ry = (radii[i], radii[i]) if ovals is None else ovals[i]
        ring = []
        for k in range(segments):
            a = 2 * math.pi * k / segments
            ring.append(bm.verts.new(p + side * math.cos(a) * rx + up * math.sin(a) * ry))
        rings.append(ring)
    for r0, r1 in zip(rings, rings[1:]):
        for k in range(segments):
            bm.faces.new((r0[k], r0[(k + 1) % segments], r1[(k + 1) % segments], r1[k]))
    if cap:
        for ring, rev in ((rings[0], True), (rings[-1], False)):
            bm.faces.new(list(reversed(ring)) if rev else ring)
    return rings


# ---------------------------------------------------------------- rigs
# Joint heads (and tails) in Blender axes at rest: +X the monster's left, -Y its front, +Z up. Each bone: (head, tail,
# parent). "L" bones are mirrored to "R". The rest pose is the idle stance the sculpt is built in.
def rig_table(spec):
    bones = {}
    for name, (head, tail, parent) in spec.items():
        if name.endswith(".L"):
            r = name[:-2] + ".R"
            pr = parent[:-2] + ".R" if parent and parent.endswith(".L") else parent
            bones[name] = (V(head), V(tail), parent)
            bones[r] = (V((-head[0], head[1], head[2])), V((-tail[0], tail[1], tail[2])), pr)
        else:
            bones[name] = (V(head), V(tail), parent)
    return bones


OGRE_RIG = {
    "Hips": ((0, 0.04, 1.12), (0, 0.03, 1.38), None),
    "Spine": ((0, 0.03, 1.38), (0, 0.04, 1.78), "Hips"),
    "Chest": ((0, 0.04, 1.78), (0, 0.02, 2.24), "Spine"),
    "Neck": ((0, 0.02, 2.24), (0, -0.2, 2.36), "Chest"),
    "Head": ((0, -0.2, 2.36), (0, -0.32, 2.66), "Neck"),
    "Jaw": ((0, -0.24, 2.34), (0, -0.54, 2.28), "Head"),
    "Shoulder.L": ((0.1, 0.04, 2.14), (0.56, 0.06, 2.16), "Chest"),
    "UpperArm.L": ((0.56, 0.06, 2.16), (0.74, 0.12, 1.62), "Shoulder.L"),
    "Forearm.L": ((0.74, 0.12, 1.62), (0.8, 0.0, 1.1), "UpperArm.L"),
    "Hand.L": ((0.8, 0.0, 1.1), (0.82, -0.06, 0.9), "Forearm.L"),
    "Fingers.L": ((0.82, -0.1, 0.95), (0.83, -0.13, 0.74), "Hand.L"),
    "Thigh.L": ((0.28, 0.04, 1.08), (0.3, -0.07, 0.6), "Hips"),
    "Shin.L": ((0.3, -0.07, 0.6), (0.32, 0.03, 0.14), "Thigh.L"),
    "Foot.L": ((0.32, 0.03, 0.14), (0.32, -0.2, 0.05), "Shin.L"),
    "Toe.L": ((0.32, -0.2, 0.05), (0.32, -0.36, 0.04), "Foot.L"),
}


def ogre_sculpt(J):
    """The Hill Ogre: a 2.8 m brute with short thick legs, a hanging gut, a hunched hump of shoulder, long heavy arms
    and a small head thrust forward under a heavy brow, with an underbite."""
    h = lambda b: J[b][0]
    side = []
    # legs: thick thighs, heavy calves, broad flat feet with three blunt toes
    side += limb([h("Thigh.L"), h("Shin.L")], [0.22, 0.16])
    side += [ellipsoid((0.29, -0.02, 0.86), (0.2, 0.21, 0.28), (8, 0, 0)),
             ellipsoid((0.33, 0.02, 0.92), (0.13, 0.15, 0.2), (0, 0, 0))]
    side += limb([h("Shin.L"), h("Foot.L")], [0.15, 0.12])
    side += [ellipsoid((0.31, 0.07, 0.42), (0.14, 0.13, 0.2), (-10, 0, 0)),  # calf
             ball(h("Shin.L") + V((0, -0.03, 0)), 0.13),  # knee
             ellipsoid((0.32, -0.1, 0.08), (0.15, 0.26, 0.085)),  # foot
             ball((0.32, 0.06, 0.1), 0.1)]  # heel
    for i, x in enumerate((0.25, 0.32, 0.39)):
        side.append(ball((x, -0.34 + 0.02 * abs(i - 1), 0.055), 0.055 - 0.008 * abs(i - 1), 3.0))
    # arms: rounded shoulder, thick upper arm and forearm, big hands
    side += [ellipsoid((0.6, 0.06, 2.1), (0.25, 0.25, 0.24)),  # deltoid
             ellipsoid((0.38, 0.14, 2.24), (0.26, 0.2, 0.16), (0, 24, 0))]  # trapezius
    side += limb([h("UpperArm.L"), h("Forearm.L")], [0.19, 0.15])
    side += [ellipsoid((0.67, 0.02, 1.86), (0.17, 0.17, 0.22), (0, 15, 0)),  # biceps
             ellipsoid((0.7, 0.16, 1.9), (0.15, 0.15, 0.24), (0, 15, 0)),  # triceps
             ball(h("Forearm.L") + V((0, 0.05, 0)), 0.13)]  # elbow
    side += limb([h("Forearm.L"), h("Hand.L")], [0.17, 0.13])
    side += [ellipsoid((0.78, 0.07, 1.4), (0.2, 0.19, 0.27), (-12, 5, 0))]  # forearm muscle
    side += [ellipsoid((0.81, -0.02, 0.99), (0.11, 0.15, 0.15), (10, 0, 0))]  # palm
    for i, dx in enumerate((-0.06, 0.0, 0.06)):
        side += limb([V((0.81 + dx, -0.1, 0.95)), V((0.82 + dx, -0.16, 0.84)), V((0.82 + dx, -0.12, 0.75))],
                     [0.055, 0.05, 0.044], s=3.0)
    side += limb([V((0.74, -0.1, 1.04)), V((0.71, -0.19, 0.96)), V((0.72, -0.2, 0.89))], [0.055, 0.047, 0.04], s=3.0)
    # torso and head (central)
    body = [ellipsoid((0, 0.06, 1.16), (0.46, 0.36, 0.28)),  # pelvis
            ellipsoid((0, -0.17, 1.38), (0.48, 0.46, 0.44), (-8, 0, 0)),  # gut
            ellipsoid((0, -0.05, 1.68), (0.5, 0.42, 0.3)),
            ellipsoid((0, 0.02, 1.96), (0.56, 0.4, 0.34), (-10, 0, 0)),  # chest
            ellipsoid((0.22, -0.24, 1.94), (0.22, 0.13, 0.17), (0, 0, 0)),
            ellipsoid((-0.22, -0.24, 1.94), (0.22, 0.13, 0.17), (0, 0, 0)),  # pecs
            ellipsoid((0, 0.22, 2.24), (0.46, 0.3, 0.27), (25, 0, 0)),  # hump
            ellipsoid((0, 0.24, 1.7), (0.42, 0.2, 0.34)),  # back
            capsule((0, 0.02, 2.24), (0, -0.2, 2.36), 0.19),  # neck
            ellipsoid((0, -0.3, 2.47), (0.2, 0.21, 0.18), (-10, 0, 0)),  # cranium
            ellipsoid((0, -0.46, 2.52), (0.2, 0.08, 0.055), (10, 0, 0)),  # brow
            ellipsoid((0, -0.41, 2.37), (0.19, 0.17, 0.11)),  # cheeks and muzzle
            ellipsoid((0, -0.49, 2.31), (0.18, 0.15, 0.08), (-8, 0, 0)),  # underbite jaw
            ellipsoid((0, -0.54, 2.42), (0.055, 0.055, 0.07), (25, 0, 0)),  # nose
            ellipsoid((0.04, -0.56, 2.4), (0.03, 0.03, 0.03)), ellipsoid((-0.04, -0.56, 2.4), (0.03, 0.03, 0.03)),
            ball((0, -0.25, 2.16), 0.15),  # dewlap
            ellipsoid((0.19, -0.27, 2.45), (0.08, 0.03, 0.065), (0, 0, -35)),
            ellipsoid((-0.19, -0.27, 2.45), (0.08, 0.03, 0.065), (0, 0, 35)),  # ears
            # carving: eye sockets under the brow, the mouth line
            ball((0.08, -0.5, 2.46), 0.038, 3.0, neg=True), ball((-0.08, -0.5, 2.46), 0.038, 3.0, neg=True),
            ellipsoid((0, -0.58, 2.345), (0.13, 0.05, 0.013), (0, 0, 0), 3.0, neg=True)]
    return mirror(side) + body


def near(co, points, radius):
    """1 at any of ``points``, falling smoothly to 0 at ``radius`` metres."""
    d = np.min([np.linalg.norm(co - np.array(p), axis=1) for p in points], axis=0)
    return smoothstep(radius, 0.0, d)


def ogre_body_detail(J, seed):
    def detail(obj):
        co = coords(obj)
        lump = fractal(co, 2.6, 4, seed) * 0.016
        f1, _ = cells(co, 15.0, seed)
        zone = smoothstep(0.05, 0.4, fractal(co, 1.4, 2, seed + 1))
        warts = smoothstep(0.34, 0.1, f1) * zone * 0.007
        # loose folds of skin across the bottom of the gut and the back of the neck
        folds = (np.sin(co[:, 2] * 70) * 0.5 + 0.5) ** 6 * 0.004 * near(co, [(0, -0.45, 1.12), (0, 0.15, 2.28)], 0.3)
        displace(obj, lump + warts - folds)
        co, nr = coords(obj), normals(obj)
        cav = curvature(obj) / 0.012
        skin, back, belly = srgb("#6c7049"), srgb("#41452f"), srgb("#958a66")
        flush, mud, wart, lip = srgb("#8a5846"), srgb("#3b3226"), srgb("#454230"), srgb("#4a2f2b")
        mottle = fractal(co, 5.0, 3, seed + 2)
        albedo = mix(skin, srgb("#5d6240"), smoothstep(-0.25, 0.35, mottle))
        albedo = mix(albedo, srgb("#86735a"), 0.35 * smoothstep(0.1, 0.5, fractal(co, 2.0, 2, seed + 14)))
        top = smoothstep(-0.1, 0.9, nr[:, 1] * 0.7 + nr[:, 2] * 0.5) * smoothstep(0.9, 1.7, co[:, 2])
        albedo = mix(albedo, back, 0.8 * top)
        front = smoothstep(0.0, 0.8, -nr[:, 1]) * smoothstep(0.9, 1.25, co[:, 2]) * smoothstep(2.2, 1.8, co[:, 2])
        albedo = mix(albedo, belly, 0.7 * front * smoothstep(0.7, 0.2, np.abs(co[:, 0])))
        joints = [J[b][0] for b in ("Forearm.L", "Forearm.R", "Shin.L", "Shin.R")]
        knuckles = [(s * (0.81 + dx), -0.16, 0.84) for s in (1, -1) for dx in (-0.06, 0, 0.06)]
        albedo = mix(albedo, flush, 0.55 * near(co, joints, 0.14) + 0.6 * near(co, knuckles, 0.06)
                     + 0.5 * near(co, [(0, -0.56, 2.43)], 0.07))
        albedo = mix(albedo, wart, 0.7 * smoothstep(0.3, 0.12, f1) * zone)
        albedo = mix(albedo, lip, 0.9 * near(co, [(0, -0.6, 2.345)], 0.07) * smoothstep(0.2, 0.6, -nr[:, 1]))
        albedo = mix(albedo, mud, smoothstep(0.32, 0.04, co[:, 2]) * 0.85)
        # three old pale scars: across the chest, the left upper arm and the brow
        for a, b, w in (((0.28, -0.36, 2.05), (-0.12, -0.42, 1.78), 0.014), ((0.72, -0.08, 1.95), (0.64, -0.12, 1.78), 0.01),
                        ((-0.12, -0.52, 2.53), (0.0, -0.55, 2.47), 0.007)):
            albedo = mix(albedo, srgb("#b39886"), 0.8 * smoothstep(w, w * 0.3, seg_distance(co, a, b)))
        albedo = albedo * (1 - 0.35 * smoothstep(0.0, 0.5, cav))[:, None] + 0.05 * smoothstep(0.0, -0.6, cav)[:, None]
        paint(obj, albedo, 0.6 + 0.2 * top - 0.1 * front + 0.1 * smoothstep(0.3, 0.04, co[:, 2]))
    return detail


def ray_ring(high, center, axis, count, offset, start=None):
    """Points on ``high``'s surface around ``axis`` through ``center``, pushed out by ``offset``, and their outward
    directions; the first ray points along ``start`` (perpendicular to the axis)."""
    axis = V(axis).normalized()
    start = (V(start) if start else axis.orthogonal()).normalized()
    side = axis.cross(start)
    points, outs = [], []
    for k in range(count):
        a = 2 * math.pi * k / count
        d = (start * math.cos(a) + side * math.sin(a)).normalized()
        hit, location, normal, _ = high.ray_cast(V(center), d, distance=3.0)
        p = (location if hit else V(center) + d * 0.1)
        points.append(p + d * offset)
        outs.append(d)
    return points, outs


def band(name, high, center, axis, height, thickness, count=24, offset=0.004, start=None, flare=0.0):
    """A closed strap around ``high`` (a belt, a cuff, a wrap): four rings of ``count`` around ``axis``."""
    axis = V(axis).normalized()
    pts, outs = ray_ring(high, center, axis, count, offset, start)
    bm = bmesh.new()
    rings = []
    for along, out in ((-height / 2, 0.0), (-height / 2, thickness + flare), (height / 2, thickness + flare), (height / 2, 0.0)):
        rings.append([bm.verts.new(p + axis * along + d * out) for p, d in zip(pts, outs)])
    for i in range(4):
        r0, r1 = rings[i], rings[(i + 1) % 4]
        for k in range(count):
            bm.faces.new((r0[k], r0[(k + 1) % count], r1[(k + 1) % count], r1[k]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    return mesh_object(name, bm)


def flap(name, high, top_center, width, length, direction, rows=6, columns=7, thickness=0.012, ragged=0.0, seed=0, offset=0.01,
         sag=(0, 0, -1)):
    """A hide or cloth flap hanging from a strap: a grid whose top row lies on ``high``'s surface (rays along
    ``direction`` back toward the body) and whose rows drop along ``sag``, kept just outside the body, with a ragged
    hem; closed with ``thickness``."""
    direction, sag = V(direction).normalized(), V(sag).normalized()
    across = direction.cross(sag).normalized()
    rng = np.random.RandomState(seed)
    grid = []
    for r in range(rows + 1):
        row = []
        for c in range(columns + 1):
            u = c / columns - 0.5
            v = r / rows
            hem = ragged * (rng.rand() if r == rows else 0.0)
            p = V(top_center) + across * (u * width * (1 + 0.15 * v)) + sag * (v * length - hem)
            # push out of the body: cast from outside back along -direction
            origin = p + direction * 0.6
            hit, loc, _, _ = high.ray_cast(origin, -direction, distance=1.2)
            if hit and (loc - origin).length < 0.6 + offset:
                p = loc + direction * offset
            row.append(p)
        grid.append(row)
    bm = bmesh.new()
    front = [[bm.verts.new(p + direction * thickness) for p in row] for row in grid]
    back = [[bm.verts.new(p) for p in row] for row in grid]
    for g, flip in ((front, False), (back, True)):
        for r in range(rows):
            for c in range(columns):
                quad = (g[r][c], g[r][c + 1], g[r + 1][c + 1], g[r + 1][c])
                bm.faces.new(tuple(reversed(quad)) if flip else quad)
    edge = [(r, 0) for r in range(rows)] + [(rows, c) for c in range(columns)] + \
           [(r, columns) for r in range(rows, 0, -1)] + [(0, c) for c in range(columns, 0, -1)]
    for (r0, c0), (r1, c1) in zip(edge, edge[1:] + edge[:1]):
        bm.faces.new((front[r0][c0], front[r1][c1], back[r1][c1], back[r0][c0]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    obj = mesh_object(name, bm)
    obj["rows"] = rows
    return obj


def sphere(name, center, radius, segments=12, rings=8, scale=(1, 1, 1)):
    bm = bmesh.new()
    bmesh.ops.create_uvsphere(bm, u_segments=segments, v_segments=rings, radius=radius)
    # BMesh can emit the same sphere with faces in a different order. Simple subdivision depends on that order,
    # which changes Blender 5.3's projected bake normals. Sort faces without changing their corner order.
    bm.verts.index_update()
    face_order = sorted(bm.faces, key=lambda face: tuple(sorted(v.index for v in face.verts)))
    for index, face in enumerate(face_order):
        face.index = index
    bm.faces.sort()
    for v in bm.verts:
        v.co = V(center) + Vector((v.co.x * scale[0], v.co.y * scale[1], v.co.z * scale[2]))
    return mesh_object(name, bm)


def eye_detail(look, iris, pupil, slit=False, sclera=None, glow=None):
    """Paint an eyeball: ``iris`` round its gaze ``look`` with a round or slit pupil, ``sclera`` behind."""
    def detail(obj):
        co, nr = coords(obj), normals(obj)
        facing = nr @ np.array(V(look).normalized())
        albedo = np.tile(srgb(sclera or "#20160e"), (len(co), 1))
        albedo = mix(albedo, srgb(iris), smoothstep(0.55, 0.75, facing))
        if slit:
            side = np.abs(nr[:, 0])
            mask = smoothstep(0.85, 0.95, facing) * smoothstep(0.18, 0.08, side)
        else:
            mask = smoothstep(0.9, 0.96, facing)
        albedo = mix(albedo, srgb(pupil), mask)
        paint(obj, albedo, 0.15)
    return detail


def solid_colour(hexes, rough, metal=0.0, seed=0, grain=0.08, scale=8.0):
    """Paint a part one colour with a little seeded grain (hexes: a colour, or (colour, darker crease colour))."""
    def detail(obj):
        co = coords(obj)
        base = srgb(hexes[0] if isinstance(hexes, tuple) else hexes)
        n = fractal(co, scale, 3, seed)
        albedo = np.outer(1 + grain * n, base)
        if isinstance(hexes, tuple):
            cav = curvature(obj) / 0.004
            albedo = mix(albedo, srgb(hexes[1]), smoothstep(0.0, 0.6, cav) * 0.8)
        paint(obj, albedo, rough, metal)
    return detail


def ogre_parts(J, seed, triangles):
    body = sculpted_part("ogre_body", ogre_sculpt(J), "warty", 0.011, int(triangles * 0.74), ogre_body_detail(J, seed),
                         weights="heat")
    high = body.high
    parts = [body]
    # yellow eyes with a dark ring, deep in their sockets
    for s, tag in ((1, "L"), (-1, "R")):
        eye = sphere(f"ogre_eye_{tag}", (s * 0.08, -0.465, 2.458), 0.028, 10, 6)
        parts.append(modelled_part(f"ogre_eye_{tag}", eye, "smooth", 2, eye_detail((s * 0.25, -1, 0.1), "#c4a440", "#140c06"), bone="Head"))
    # tusks from the underbite, curving up past the upper lip
    for s, tag in ((1, "L"), (-1, "R")):
        bm = bmesh.new()
        path = [(s * 0.09, -0.6, 2.31), (s * 0.096, -0.64, 2.36), (s * 0.108, -0.648, 2.41), (s * 0.13, -0.625, 2.46)]
        tube(bm, path, [0.026, 0.022, 0.014, 0.002], 8)
        tusk = mesh_object(f"ogre_tusk_{tag}", bm)
        parts.append(modelled_part(f"ogre_tusk_{tag}", tusk, "bone", 1, solid_colour(("#d9cda6", "#7d6d4a"), 0.45, seed=seed + 3), bone="Jaw"))
    # a broad leather belt under the gut, a bone buckle and a hide kilt front and back
    belt = band("ogre_belt", high, (0, 0.02, 1.1), (0, 0, 1), 0.12, 0.03, 28, 0.006, start=(0, -1, 0))
    parts.append(modelled_part("ogre_belt", belt, "leather", 1, solid_colour(("#4a2c1a", "#24150c"), 0.7, seed=seed + 4), weights="body"))
    buckle = sphere("ogre_buckle", (0, -0.5, 1.12), 0.06, 10, 6, (1.3, 0.5, 1.0))
    parts.append(modelled_part("ogre_buckle", buckle, "bone", 1, solid_colour(("#cdbf98", "#6f6040"), 0.5, seed=seed + 5), weights="body"))
    kilt_front = flap("ogre_kilt_front", high, (0, -0.3, 1.04), 0.62, 0.42, (0, -1, 0), 5, 7, 0.014, 0.08, seed, 0.02)
    kilt_back = flap("ogre_kilt_back", high, (0, 0.3, 1.04), 0.7, 0.46, (0, 1, 0), 5, 7, 0.014, 0.08, seed + 1, 0.02)

    def hide(obj):
        co = coords(obj)
        n = fractal(co, 9.0, 3, seed + 6)
        spots = smoothstep(0.1, 0.4, fractal(co, 4.0, 2, seed + 7))
        albedo = mix(mix(srgb("#7a5a3c"), srgb("#5a3f28"), smoothstep(-0.3, 0.3, n)), srgb("#3a2818"), 0.6 * spots)
        paint(obj, albedo, 0.8)
    for kilt in (kilt_front, kilt_back):
        parts.append(modelled_part(kilt.name, kilt, "leather", 1, hide, weights="kilt"))
    # an iron shackle cuff on the left wrist and a leather wrap on the club hand
    cuff = band("ogre_cuff", high, J["Hand.L"][0] + V((0, 0.03, 0.1)), J["Forearm.L"][1] - J["Forearm.L"][0], 0.1, 0.022, 16, 0.004)
    parts.append(modelled_part("ogre_cuff", cuff, "metal", 1, solid_colour(("#4b4744", "#2b1a10"), 0.55, 0.7, seed + 8), bone="Forearm.L"))
    wrap = band("ogre_wrap", high, J["Hand.R"][0] + V((0, 0.03, 0.1)), J["Forearm.R"][1] - J["Forearm.R"][0], 0.12, 0.012, 16, 0.003)
    parts.append(modelled_part("ogre_wrap", wrap, "leather", 1, solid_colour(("#6b4a2e", "#2e1d10"), 0.75, seed=seed + 9), bone="Forearm.R"))
    parts += ogre_club(J, seed, int(triangles * 0.1))
    return parts


OGRE_CLUB = {"grip": (-0.82, -0.12, 0.88), "tip": (-0.84, -1.04, 0.2)}


def ogre_club(J, seed, triangles):
    """A gnarled tree-limb club, thickest at its head, set with iron studs, held at its grip in the right fist."""
    grip, tip = V(OGRE_CLUB["grip"]), V(OGRE_CLUB["tip"])
    axis = (tip - grip).normalized()
    side = axis.cross(Vector((0, 0, 1))).normalized()
    up = side.cross(axis).normalized()
    at = lambda u, s=0.0, w=0.0: grip + axis * (u * (tip - grip).length) + side * s + up * w
    els = limb([at(-0.12), at(0.2, 0.01), at(0.45, -0.015, 0.01), at(0.7, 0.01, -0.01), at(0.97)],
               [0.042, 0.048, 0.07, 0.105, 0.12], s=2.5)
    els += [ball(at(0.86, 0.06, 0.04), 0.07, 2.5), ball(at(0.78, -0.07, -0.02), 0.06, 2.5), ball(at(0.93, -0.03, 0.07), 0.065, 2.5),
            ball(at(0.55, 0.05, -0.03), 0.04, 3.0), ball(at(0.98, 0.04, -0.06), 0.06, 2.5)]

    def bark(obj):
        co = coords(obj)
        rel = co - np.array(grip)
        u = rel @ np.array(axis) / (tip - grip).length
        grooves = fractal(co * np.array([1, 1, 1]), 18.0, 3, seed + 10)
        displace(obj, 0.006 * grooves + 0.004 * fractal(co, 6.0, 2, seed + 11))
        cav = curvature(obj) / 0.006
        albedo = mix(srgb("#6a5237"), srgb("#3d2c1c"), smoothstep(-0.2, 0.4, grooves))
        albedo = mix(albedo, srgb("#9a8160"), 0.6 * smoothstep(0.0, -0.6, cav))
        albedo = mix(albedo, srgb("#2f1c12"), smoothstep(0.24, 0.2, u) * smoothstep(-0.13, -0.09, u))  # leather-wrapped grip
        albedo = mix(albedo, srgb("#4a1e12"), 0.5 * smoothstep(0.75, 1.0, u) * smoothstep(0.2, 0.5, fractal(co, 7, 2, seed + 12)))  # old blood
        albedo = albedo * (1 - 0.4 * smoothstep(0.0, 0.5, cav))[:, None]
        paint(obj, albedo, 0.85)
    club = sculpted_part("ogre_club", els, "bark", 0.009, triangles - 160, bark, bone="Weapon")
    parts = [club]
    bm = bmesh.new()
    for k, (u, a) in enumerate(((0.88, 20), (0.8, 140), (0.92, 250), (0.72, 300), (0.96, 80))):
        d = side * math.cos(math.radians(a)) + up * math.sin(math.radians(a))
        hit, loc, nrm, _ = club.high.ray_cast(at(u) + d * 0.5, -d, distance=1.0)
        base = loc if hit else at(u) + d * 0.1
        tube(bm, [base - d * 0.01, base + d * 0.025, base + d * 0.055], [0.022, 0.016, 0.002], 6)
    studs = mesh_object("ogre_studs", bm)
    parts.append(modelled_part("ogre_studs", studs, "metal", 1, solid_colour(("#3f3c3a", "#5a2e16"), 0.45, 0.85, seed + 13), bone="Weapon"))
    return parts


MIREFIN_RIG = {
    "Hips": ((0, 0.06, 0.78), (0, 0.04, 0.98), None),
    "Spine": ((0, 0.04, 0.98), (0, 0.01, 1.2), "Hips"),
    "Chest": ((0, 0.01, 1.2), (0, -0.07, 1.37), "Spine"),
    "Neck": ((0, -0.07, 1.37), (0, -0.15, 1.44), "Chest"),
    "Head": ((0, -0.15, 1.44), (0, -0.37, 1.49), "Neck"),
    "Jaw": ((0, -0.13, 1.4), (0, -0.39, 1.34), "Head"),
    "Tail": ((0, 0.14, 0.8), (0, 0.31, 0.7), "Hips"),
    "Tail2": ((0, 0.31, 0.7), (0, 0.5, 0.6), "Tail"),
    "Shoulder.L": ((0.05, -0.03, 1.31), (0.21, -0.03, 1.31), "Chest"),
    "UpperArm.L": ((0.21, -0.03, 1.31), (0.29, -0.02, 1.04), "Shoulder.L"),
    "Forearm.L": ((0.29, -0.02, 1.04), (0.3, -0.15, 0.79), "UpperArm.L"),
    "Hand.L": ((0.3, -0.15, 0.79), (0.31, -0.2, 0.68), "Forearm.L"),
    "Fingers.L": ((0.31, -0.2, 0.68), (0.31, -0.25, 0.53), "Hand.L"),
    "Thigh.L": ((0.12, 0.06, 0.76), (0.15, -0.11, 0.44), "Hips"),
    "Shin.L": ((0.15, -0.11, 0.44), (0.16, 0.06, 0.1), "Thigh.L"),
    "Foot.L": ((0.16, 0.06, 0.1), (0.17, -0.1, 0.035), "Shin.L"),
    "Toe.L": ((0.17, -0.1, 0.035), (0.18, -0.25, 0.02), "Foot.L"),
}


def mirefin_sculpt(J):
    """The Mirefin Lurker: a hunched, crouching fish-man 1.6 m tall to its crest, with a broad flat head and a wide
    jutting jaw, bulging side eyes, gill flaps, a short thick tail, long arms ending in webbed claws and long webbed
    feet."""
    h = lambda b: J[b][0]
    side = []
    side += limb([h("Thigh.L"), h("Shin.L")], [0.09, 0.065])
    side += [ellipsoid((0.14, -0.03, 0.6), (0.085, 0.1, 0.15), (55, 0, 0)), ball(h("Shin.L") + V((0, -0.015, 0)), 0.06)]
    side += limb([h("Shin.L"), h("Foot.L")], [0.06, 0.042])
    side += [ellipsoid((0.155, -0.04, 0.3), (0.06, 0.06, 0.13), (-30, 0, 0)),  # calf
             ellipsoid((0.165, -0.06, 0.035), (0.065, 0.13, 0.03)), ball((0.16, 0.07, 0.06), 0.04)]  # foot, heel
    for dx in (-0.045, 0.0, 0.05):
        side += limb([V((0.17 + dx * 0.5, -0.12, 0.03)), V((0.17 + dx, -0.2, 0.022)), V((0.17 + dx * 1.3, -0.27, 0.018))],
                     [0.02, 0.016, 0.011], s=3.0)
    side += [ellipsoid((0.17, -0.2, 0.018), (0.07, 0.07, 0.007), (0, 0, 0), 3.0)]  # toe webbing
    side += [ellipsoid((0.2, -0.03, 1.29), (0.08, 0.08, 0.08))]  # shoulder
    side += limb([h("UpperArm.L"), h("Forearm.L")], [0.058, 0.045])
    side += [ellipsoid((0.26, -0.03, 1.18), (0.06, 0.06, 0.1), (0, 15, 0)), ball(h("Forearm.L"), 0.045)]
    side += limb([h("Forearm.L"), h("Hand.L")], [0.048, 0.034])
    side += [ellipsoid((0.3, -0.08, 0.94), (0.055, 0.055, 0.1), (-25, 0, 0))]
    side += [ellipsoid((0.305, -0.18, 0.72), (0.035, 0.05, 0.06), (30, 0, 0))]  # palm
    for dx in (-0.03, 0.0, 0.03):
        side += limb([V((0.305 + dx * 0.5, -0.2, 0.68)), V((0.305 + dx, -0.23, 0.6)), V((0.305 + dx * 1.3, -0.24, 0.535))],
                     [0.015, 0.012, 0.009], s=3.0)
    side += [ellipsoid((0.305, -0.225, 0.6), (0.045, 0.012, 0.065), (25, 0, 0), 3.0)]  # finger webbing
    side += [ellipsoid((0.125, -0.13, 1.38), (0.025, 0.07, 0.07), (0, 0, -15), 3.0)]  # gill flap
    side += [ball((0.12, -0.27, 1.5), 0.05, 2.5)]  # eye bulge
    body = [ellipsoid((0, 0.05, 0.8), (0.17, 0.14, 0.12)),  # pelvis
            ellipsoid((0, 0.01, 0.98), (0.17, 0.15, 0.18)),  # belly
            ellipsoid((0, -0.03, 1.2), (0.21, 0.16, 0.17), (-25, 0, 0)),  # chest
            ellipsoid((0, 0.08, 1.24), (0.17, 0.13, 0.17), (-20, 0, 0)),  # hunched back
            capsule((0, -0.04, 1.33), (0, -0.17, 1.44), 0.12),  # thick neck
            ellipsoid((0, -0.21, 1.47), (0.16, 0.19, 0.1), (8, 0, 0)),  # broad flat head
            ellipsoid((0, -0.33, 1.435), (0.14, 0.09, 0.055)),  # snout
            ellipsoid((0, -0.33, 1.365), (0.155, 0.15, 0.05), (-14, 0, 0)),  # jutting lower jaw
            ellipsoid((0, -0.1, 1.33), (0.13, 0.1, 0.06)),  # throat
            ellipsoid((0.1, -0.29, 1.548), (0.065, 0.035, 0.022), (0, 0, 22), 3.0),
            ellipsoid((-0.1, -0.29, 1.548), (0.065, 0.035, 0.022), (0, 0, -22), 3.0),  # scowling brow ridges
            ellipsoid((0, -0.395, 1.398), (0.125, 0.08, 0.017), (0, 0, 0), 3.0, neg=True),  # gaping mouth
            ball((0.12, -0.3, 1.505), 0.033, 3.0, neg=True), ball((-0.12, -0.3, 1.505), 0.033, 3.0, neg=True)]  # eye seats
    body += limb([V((0, 0.12, 0.82)), V((0, 0.3, 0.7)), V((0, 0.42, 0.63)), V((0, 0.5, 0.6))], [0.085, 0.055, 0.03, 0.016])
    return mirror(side) + body


def mirefin_body_detail(J, seed):
    def detail(obj):
        co = coords(obj)
        f1, f2 = cells(co, 42.0, seed)
        scales = smoothstep(0.0, 0.25, f2 - f1)
        displace(obj, fractal(co, 6.0, 3, seed) * 0.004 + 0.0012 * scales)
        co, nr = coords(obj), normals(obj)
        cav = curvature(obj) / 0.006
        back, flank, belly = srgb("#1f3a35"), srgb("#3b665c"), srgb("#8d8c6a")
        top = smoothstep(-0.2, 0.7, nr[:, 1] * 0.8 + nr[:, 2] * 0.4)
        under = smoothstep(0.1, 0.7, -nr[:, 1] * 0.8 - nr[:, 2] * 0.5) * (smoothstep(0.7, 0.85, co[:, 2]))
        albedo = mix(flank, back, top)
        # dark perch bars down the flanks and the tail, and dark spots over the back
        bars = smoothstep(0.55, 0.85, np.sin(co[:, 2] * 34 + co[:, 1] * 12) * 0.5 + 0.5) * smoothstep(0.1, 0.7, np.abs(nr[:, 0]))
        albedo = mix(albedo, srgb("#1d3633"), 0.65 * bars * smoothstep(0.75, 0.9, co[:, 2]) * smoothstep(1.4, 1.25, co[:, 2]))
        sp1, _ = cells(co, 11.0, seed + 1)
        albedo = mix(albedo, srgb("#18302d"), 0.7 * smoothstep(0.22, 0.12, sp1) * top)
        mottle = smoothstep(-0.2, 0.4, fractal(co, 16.0, 3, seed + 2))
        albedo = mix(albedo, mix(belly, srgb("#6f7456"), mottle), 0.85 * under * smoothstep(0.3, 0.08, np.abs(co[:, 0])))
        mouth = near(co, [(0, -0.4, 1.398), (0.1, -0.36, 1.4), (-0.1, -0.36, 1.4)], 0.07) * smoothstep(0.02, 0.0, np.abs(co[:, 2] - 1.398))
        albedo = mix(albedo, srgb("#3a1010"), 0.95 * mouth)
        albedo = mix(albedo, srgb("#122220"), 0.6 * near(co, [(s * 0.1, -0.3, 1.552) for s in (1, -1)], 0.05))  # dark brows
        albedo = mix(albedo, srgb("#1a1412"), 0.8 * near(co, [(s * 0.305, -0.24, 0.53) for s in (1, -1)]
                                                          + [(s * (0.17 + dx * 1.3), -0.27, 0.018) for s in (1, -1) for dx in (-0.045, 0, 0.05)], 0.03))
        albedo = mix(albedo, srgb("#9a3f2c"), 0.6 * near(co, [(s * 0.125, -0.13, 1.38) for s in (1, -1)], 0.06))  # red gills
        albedo = albedo * (1 - 0.4 * smoothstep(0.0, 0.5, cav))[:, None] * (1 - 0.25 * scales[:, None] * 0.5)
        albedo = albedo + 0.04 * smoothstep(0.0, -0.6, cav)[:, None]
        paint(obj, albedo, 0.32 + 0.15 * under + 0.1 * scales)
    return detail


def fin(name, high, points, heights, normal_hint, thickness=0.006, spines=0.0, offset=0.004):
    """A fin membrane standing off ``high``'s surface along ``points`` (rays cast back toward the body along
    -normal_hint find its root), ``heights`` tall, its edge scalloped between spines."""
    hint = V(normal_hint).normalized()
    bm = bmesh.new()
    roots, tips = [], []
    for i, (p, height) in enumerate(zip(points, heights)):
        origin = V(p) + hint * 0.4
        hit, loc, nrm, _ = high.ray_cast(origin, -hint, distance=0.8)
        root = (loc if hit else V(p)) - hint * offset
        scallop = 0.75 if (spines and i % 2) else 1.0
        roots.append(root)
        tips.append(root + hint * height * scallop)
    across = (V(points[-1]) - V(points[0])).normalized().cross(hint).normalized() * thickness / 2
    a = [bm.verts.new(r + across) for r in roots] + [bm.verts.new(t + across) for t in reversed(tips)]
    b = [bm.verts.new(r - across) for r in roots] + [bm.verts.new(t - across) for t in reversed(tips)]
    n = len(a)
    half = len(roots)
    for i in range(half - 1):
        j = n - 1 - i
        bm.faces.new((a[i], a[i + 1], a[j - 1], a[j]))
        bm.faces.new((b[j], b[j - 1], b[i + 1], b[i]))
    for k in range(n):
        bm.faces.new((a[k], b[k], b[(k + 1) % n], a[(k + 1) % n]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    return mesh_object(name, bm)


def fin_detail(seed):
    def detail(obj):
        co = coords(obj)
        rays = np.sin(co[:, 1] * 140 + co[:, 0] * 140) * 0.5 + 0.5
        albedo = mix(srgb("#3b8f84"), srgb("#8a3a2c"), 0.55 * smoothstep(0.3, 0.9, fractal(co, 9.0, 2, seed)))
        albedo = mix(albedo, srgb("#173b36"), 0.6 * smoothstep(0.75, 0.95, rays))
        paint(obj, albedo, 0.4)
    return detail


def mirefin_parts(J, seed, triangles):
    body = sculpted_part("mirefin_body", mirefin_sculpt(J), "scales", 0.0065, int(triangles * 0.7), mirefin_body_detail(J, seed),
                         weights="heat")
    high, parts = body.high, [body]
    for s, tag in ((1, "L"), (-1, "R")):
        eye = sphere(f"mirefin_eye_{tag}", (s * 0.127, -0.296, 1.506), 0.032, 12, 8)
        parts.append(modelled_part(f"mirefin_eye_{tag}", eye, "smooth", 2, eye_detail((s * 0.7, -0.7, 0.0), "#f2b630", "#050403", sclera="#b8501c"), bone="Head"))
    # needle teeth along both jaws; the lower ones jut up outside the lip
    bm_up, bm_low = bmesh.new(), bmesh.new()
    for k in range(9):
        a = math.radians(-64 + 16 * k)
        x, y = 0.11 * math.sin(a), -0.33 - 0.07 * math.cos(a)
        length = 0.034 - 0.012 * abs(math.sin(a))
        tube(bm_up, [(x, y + 0.01, 1.414), (x * 1.02, y - 0.002, 1.414 - length)], [0.006, 0.0008], 5)
        tube(bm_low, [(x * 1.03, y - 0.004, 1.38), (x * 1.06, y - 0.016, 1.38 + length * 1.25)], [0.007, 0.0008], 5)
    for bm, bone, tag in ((bm_up, "Head", "upper"), (bm_low, "Jaw", "lower")):
        teeth = mesh_object(f"mirefin_teeth_{tag}", bm)
        parts.append(modelled_part(teeth.name, teeth, "bone", 1, solid_colour(("#e3dcc4", "#8a7f62"), 0.35, seed=seed + 2), bone=bone))
    # claws on fingers and toes
    bm = bmesh.new()
    for s in (1, -1):
        for dx in (-0.03, 0.0, 0.03):
            tip = V((s * (0.305 + dx * 1.3), -0.24, 0.535))
            tube(bm, [tip + V((0, 0.006, 0.012)), tip + V((0, -0.012, -0.02)), tip + V((0, -0.006, -0.045))], [0.008, 0.006, 0.0008], 6)
    claws = mesh_object("mirefin_claws", bm)
    parts.append(modelled_part("mirefin_claws", claws, "bone", 1, solid_colour(("#2a2420", "#0e0b09"), 0.4, seed=seed + 3), bone=None, weights="body"))
    # catfish barbels from the corners of the snout
    bm = bmesh.new()
    for s in (1, -1):
        tube(bm, [(s * 0.1, -0.4, 1.415), (s * 0.135, -0.425, 1.375), (s * 0.15, -0.415, 1.32), (s * 0.15, -0.39, 1.27)],
             [0.016, 0.012, 0.008, 0.003], 7)
    barbels = mesh_object("mirefin_barbels", bm)
    parts.append(modelled_part("mirefin_barbels", barbels, "skin", 1, solid_colour(("#3f6f63", "#1c3530"), 0.4, seed=seed + 12), bone="Head"))
    # a tall spined crest from the crown down the spine, gill-fins behind the jaw, forearm fins and the tail fin
    crest_pts, crest_h = [], []
    for i in range(16):
        y = -0.27 + 0.034 * i
        hit, loc, _, _ = high.ray_cast(V((0, y, 2.5)), V((0, 0, -1)), distance=2.0)
        crest_pts.append(loc if hit else V((0, y, 1.2)))
        crest_h.append(0.045 + 0.1 * math.sin(math.pi * min(1.0, (i + 1) / 5)) ** 0.7 * (1 - i / 19))
    crest = fin("mirefin_crest", high, crest_pts, crest_h, (0, 0.35, 1), 0.007, spines=1)
    parts.append(modelled_part("mirefin_crest", crest, "fin", 1, fin_detail(seed + 4), weights="body"))
    for s, tag in ((1, "L"), (-1, "R")):
        fore = [J["Forearm.L"][0] * (1 - u) + J["Hand.L"][0] * u for u in (0.05, 0.3, 0.55, 0.8, 0.95)]
        fore = [(s * p.x, p.y + 0.04, p.z) for p in fore]
        f = fin(f"mirefin_armfin_{tag}", high, fore, [0.03, 0.07, 0.08, 0.06, 0.02], (s * 0.5, 1, 0.2), 0.005, spines=1)
        parts.append(modelled_part(f.name, f, "fin", 1, fin_detail(seed + 5), bone=f"Forearm.{tag}"))
        g = fin(f"mirefin_gillfin_{tag}", high, [(s * 0.14, -0.2 + 0.03 * i, 1.46 - 0.025 * i) for i in range(4)],
                [0.04, 0.07, 0.06, 0.03], (s, 0.6, 0.3), 0.004, spines=1)
        parts.append(modelled_part(g.name, g, "fin", 1, fin_detail(seed + 6), bone="Head"))
    tailfin = fin("mirefin_tailfin", high, [(0, 0.3 + 0.05 * i, 0.72 - 0.028 * i) for i in range(5)],
                  [0.04, 0.07, 0.09, 0.1, 0.07], (0, 0.45, 1), 0.006, spines=1)
    parts.append(modelled_part("mirefin_tailfin", tailfin, "fin", 1, fin_detail(seed + 7), bone="Tail2"))
    # a strap of woven reed from the right shoulder to the left hip with a shell, a cord belt and a ragged loincloth
    strap = band("mirefin_strap", high, (0, -0.0, 1.12), (0.55, 0.05, 1), 0.045, 0.01, 28, 0.004, start=(0, -1, 0))
    parts.append(modelled_part("mirefin_strap", strap, "leather", 1, solid_colour(("#6e5a3a", "#2c2416"), 0.75, seed=seed + 8), weights="body"))
    shell = sphere("mirefin_shell", (0.07, -0.2, 1.17), 0.04, 10, 6, (1.0, 0.35, 1.2))
    parts.append(modelled_part("mirefin_shell", shell, "bone", 1, solid_colour(("#b8a283", "#6a4a3a"), 0.4, seed=seed + 9), weights="body"))
    belt = band("mirefin_belt", high, (0, 0.04, 0.84), (0, 0, 1), 0.035, 0.012, 24, 0.004, start=(0, -1, 0))
    parts.append(modelled_part("mirefin_belt", belt, "leather", 1, solid_colour(("#5b4a30", "#2a2214"), 0.8, seed=seed + 10), weights="body"))
    loin = flap("mirefin_loin", high, (0, -0.13, 0.82), 0.22, 0.26, (0, -1, 0), 5, 5, 0.008, 0.07, seed, 0.012)

    def rag(obj):
        co = coords(obj)
        albedo = mix(srgb("#6b5d3a"), srgb("#3e4a2c"), smoothstep(-0.3, 0.4, fractal(co, 10.0, 3, seed + 11)))
        paint(obj, albedo, 0.85)
    parts.append(modelled_part("mirefin_loin", loin, "cloth", 1, rag, weights="kilt"))
    return parts


SKELETON_RIG = {
    "Hips": ((0, 0.0, 0.86), (0, 0.0, 0.98), None),
    "Spine": ((0, 0.01, 0.98), (0, 0.025, 1.16), "Hips"),
    "Chest": ((0, 0.025, 1.16), (0, 0.0, 1.34), "Spine"),
    "Neck": ((0, 0.0, 1.34), (0, -0.01, 1.42), "Chest"),
    "Head": ((0, -0.01, 1.42), (0, -0.02, 1.6), "Neck"),
    "Jaw": ((0, 0.0, 1.45), (0, -0.09, 1.41), "Head"),
    "Shoulder.L": ((0.03, 0.0, 1.32), (0.165, 0.025, 1.33), "Chest"),
    "UpperArm.L": ((0.165, 0.025, 1.33), (0.2, 0.045, 1.06), "Shoulder.L"),
    "Forearm.L": ((0.2, 0.045, 1.06), (0.22, 0.0, 0.83), "UpperArm.L"),
    "Hand.L": ((0.22, 0.0, 0.83), (0.225, -0.01, 0.75), "Forearm.L"),
    "Fingers.L": ((0.225, -0.01, 0.75), (0.23, -0.02, 0.68), "Hand.L"),
    "Thigh.L": ((0.085, 0.0, 0.84), (0.095, -0.02, 0.47), "Hips"),
    "Shin.L": ((0.095, -0.02, 0.47), (0.095, 0.02, 0.075), "Thigh.L"),
    "Foot.L": ((0.095, 0.02, 0.075), (0.098, -0.09, 0.022), "Shin.L"),
    "Toe.L": ((0.098, -0.09, 0.022), (0.1, -0.16, 0.015), "Foot.L"),
}
SKELETON_SWORD = {"grip": (-0.225, -0.035, 0.79), "tip": (-0.23, -0.53, 0.17)}


def bone_detail(seed, stain=0.5):
    """Aged bone: pitted grain, dirt in every crease, worn pale ridges, brown stains."""
    def detail(obj):
        co = coords(obj)
        displace(obj, fractal(co, 30.0, 3, seed) * 0.0012 + fractal(co, 8.0, 2, seed + 1) * 0.0015)
        cav = curvature(obj) / 0.003
        base = mix(srgb("#d3c7a2"), srgb("#b9a983"), smoothstep(-0.3, 0.4, fractal(co, 6.0, 3, seed + 2)))
        base = mix(base, srgb("#7a5f3e"), stain * 0.6 * smoothstep(0.2, 0.55, fractal(co, 3.0, 3, seed + 3)))
        base = mix(base, srgb("#3e3122"), 0.85 * smoothstep(0.05, 0.6, cav))
        base = mix(base, srgb("#ece4cc"), 0.5 * smoothstep(-0.1, -0.7, cav))
        paint(obj, base, 0.72 - 0.15 * smoothstep(-0.1, -0.7, cav))
    return detail


def skeleton_pieces(J):
    """Each bone of the skeleton as its own sculpt: (name, joint, elements, triangle share, voxel)."""
    pieces = []
    cranium = [ellipsoid((0, 0.005, 1.525), (0.09, 0.105, 0.088)),
               ellipsoid((0, -0.065, 1.48), (0.07, 0.05, 0.05)),  # maxilla
               ellipsoid((0.058, -0.06, 1.48), (0.03, 0.035, 0.022), (0, 0, -20)),
               ellipsoid((-0.058, -0.06, 1.48), (0.03, 0.035, 0.022), (0, 0, 20)),  # cheekbones
               ellipsoid((0, -0.075, 1.525), (0.075, 0.03, 0.02)),  # brow
               ball((0.034, -0.088, 1.497), 0.026, 3.0, neg=True), ball((-0.034, -0.088, 1.497), 0.026, 3.0, neg=True),
               ellipsoid((0, -0.105, 1.465), (0.012, 0.02, 0.016), (0, 0, 0), 3.0, neg=True),
               ellipsoid((0.083, 0.0, 1.49), (0.012, 0.02, 0.015), (0, 0, 0), 3.0, neg=True),
               ellipsoid((-0.083, 0.0, 1.49), (0.012, 0.02, 0.015), (0, 0, 0), 3.0, neg=True)]
    pieces.append(("skull", "Head", cranium, 0.14, 0.0045))
    jaw = []
    for s in (1, -1):
        jaw += limb([V((s * 0.065, 0.005, 1.465)), V((s * 0.06, -0.01, 1.425)), V((s * 0.045, -0.06, 1.42)), V((0, -0.09, 1.418))],
                    [0.012, 0.013, 0.012, 0.012], s=3.0)
    pieces.append(("mandible", "Jaw", jaw, 0.04, 0.004))
    neck = [ball((0, 0.01 - 0.003 * i, 1.355 + 0.025 * i), 0.019, 3.0) for i in range(3)]
    neck += [ellipsoid((0, 0.03 - 0.003 * i, 1.355 + 0.025 * i), (0.008, 0.02, 0.008), (0, 0, 0), 3.0) for i in range(3)]
    pieces.append(("cervical", "Neck", neck, 0.03, 0.004))
    rib = []
    spine_line = [V((0, 0.05, 1.16 + 0.025 * i)) for i in range(8)]
    rib += limb(spine_line, [0.018] * 8, s=3.0)
    rib += [ellipsoid((0, 0.075, 1.18 + 0.025 * i), (0.008, 0.02, 0.008), (30, 0, 0), 3.0) for i in range(8)]
    rib += limb([V((0, -0.1, 1.17)), V((0, -0.11, 1.24)), V((0, -0.105, 1.31))], [0.016, 0.017, 0.015], s=3.0)  # sternum
    for i in range(7):
        z = 1.3 - 0.022 * i
        w = 0.1 + 0.035 * math.sin(math.pi * (i + 1.5) / 8.5)
        for s in (1, -1):
            pts = [V((s * 0.01, 0.05, z + 0.01)), V((s * w * 0.75, 0.065, z)), V((s * w, 0.0, z - 0.02 - 0.004 * i)),
                   V((s * w * 0.8, -0.075, z - 0.04 - 0.006 * i)), V((s * 0.025, -0.1, z - 0.045 - 0.008 * i))]
            if i >= 5:
                pts = pts[:4]
            rib += limb(pts, [0.008] * len(pts), s=4.0)
    pieces.append(("ribcage", "Chest", rib, 0.24, 0.004))
    for s, tag in ((1, "L"), (-1, "R")):
        clav = limb([V((s * 0.025, -0.07, 1.32)), V((s * 0.09, -0.06, 1.335)), V((s * 0.16, 0.0, 1.34))], [0.01, 0.009, 0.011], s=3.0)
        scap = [ellipsoid((s * 0.095, 0.08, 1.27), (0.05, 0.012, 0.065), (0, 0, s * 15), 3.0),
                capsule((s * 0.06, 0.09, 1.3), (s * 0.15, 0.06, 1.32), 0.009, 3.0)]
        pieces.append((f"shoulder_{tag}", f"Shoulder.{tag}", clav + scap, 0.04, 0.004))
    lumbar = [ball((0, 0.045, 0.99 + 0.035 * i), 0.024, 3.0) for i in range(5)]
    lumbar += [ellipsoid((s * 0.02, 0.05, 0.99 + 0.035 * i), (0.025, 0.007, 0.006), (0, 0, 0), 3.0) for i in range(5) for s in (1, -1)]
    pieces.append(("lumbar", "Spine", lumbar, 0.05, 0.004))
    pelvis = []
    for s in (1, -1):
        pelvis += [ellipsoid((s * 0.085, 0.02, 0.93), (0.055, 0.02, 0.06), (0, 30, s * -25), 2.5),
                   capsule((s * 0.07, 0.03, 0.89), (s * 0.075, -0.035, 0.84), 0.016, 3.0),
                   capsule((s * 0.075, -0.035, 0.84), (s * 0.025, -0.06, 0.82), 0.013, 3.0),
                   ball((s * 0.082, 0.0, 0.845), 0.025, 3.0)]
    pelvis += [ellipsoid((0, 0.055, 0.9), (0.03, 0.018, 0.05), (15, 0, 0), 3.0)]
    pieces.append(("pelvis", "Hips", pelvis, 0.08, 0.004))
    for s, tag in ((1, "L"), (-1, "R")):
        m = lambda p: V((s * p[0], p[1], p[2]))
        ua, fa, hd = J[f"UpperArm.{tag}"], J[f"Forearm.{tag}"], J[f"Hand.{tag}"]
        pieces.append((f"humerus_{tag}", f"UpperArm.{tag}", [capsule(ua[0], ua[1], 0.012, 3.0), ball(ua[0], 0.022, 3.0),
                                                            ellipsoid(ua[1], (0.026, 0.016, 0.014), (0, 0, 0), 3.0)], 0.03, 0.004))
        pieces.append((f"forearm_{tag}", f"Forearm.{tag}", [capsule(fa[0] + m((0.008, 0, 0)), fa[1] + m((0.01, 0, 0)), 0.009, 3.0),
                                                           capsule(fa[0] + m((-0.008, 0.01, 0)), fa[1] + m((-0.01, 0, 0)), 0.008, 3.0),
                                                           ball(fa[0] + m((0, 0.012, 0)), 0.016, 3.0)], 0.03, 0.0035))
        palm = [ellipsoid(hd[0] + (hd[1] - hd[0]) * 0.5, (0.024, 0.012, 0.035), (0, 0, 0), 2.5)]
        pieces.append((f"hand_{tag}", f"Hand.{tag}", palm + [capsule(hd[0] + m((dx, 0, -0.02)), hd[1] + m((dx * 1.2, 0, 0)), 0.006, 3.0)
                                                             for dx in (-0.016, -0.005, 0.006, 0.017)], 0.025, 0.003))
        fg = J[f"Fingers.{tag}"]
        fingers = []
        for dx in (-0.017, -0.006, 0.006, 0.018):
            a, b = fg[0] + m((dx, 0, 0)), fg[1] + m((dx * 1.1, -0.01, 0))
            fingers += limb([a, a + (b - a) * 0.5, b], [0.006, 0.0055, 0.005], s=3.5)
        thumb_a = hd[0] + m((-0.02, -0.012, -0.03))
        fingers += limb([thumb_a, thumb_a + m((-0.012, -0.02, -0.025)), thumb_a + m((-0.012, -0.03, -0.05))], [0.007, 0.006, 0.005], s=3.5)
        pieces.append((f"fingers_{tag}", f"Fingers.{tag}", fingers, 0.035, 0.0028))
        th, sh, ft, to = J[f"Thigh.{tag}"], J[f"Shin.{tag}"], J[f"Foot.{tag}"], J[f"Toe.{tag}"]
        pieces.append((f"femur_{tag}", f"Thigh.{tag}", [capsule(th[0], th[1], 0.015, 3.0), ball(th[0] + m((0.0, 0.0, 0.005)), 0.024, 3.0),
                                                       ellipsoid(th[1] + V((0, 0.005, 0.01)), (0.03, 0.022, 0.02), (0, 0, 0), 3.0)], 0.035, 0.004))
        pieces.append((f"shin_{tag}", f"Shin.{tag}", [capsule(sh[0], sh[1], 0.013, 3.0), capsule(sh[0] + m((0.022, 0.01, -0.02)), sh[1] + m((0.018, 0.005, 0.01)), 0.006, 3.0),
                                                     ellipsoid(sh[0] + V((0, 0, -0.01)), (0.027, 0.022, 0.018), (0, 0, 0), 3.0),
                                                     ball(sh[0] + V((0, -0.028, 0.012)), 0.016, 3.0)], 0.035, 0.004))
        foot = [ellipsoid(ft[0] + V((0, -0.01, -0.015)), (0.022, 0.035, 0.022), (0, 0, 0), 2.5)]
        foot += [capsule(ft[0] + m((dx, -0.03, -0.02)), ft[1] + m((dx * 1.5, 0, 0)), 0.006, 3.0) for dx in (-0.016, -0.006, 0.004, 0.014, 0.024)]
        pieces.append((f"foot_{tag}", f"Foot.{tag}", foot, 0.03, 0.0035))
        toes = [capsule(to[0] + m((dx * 1.5, 0, 0)), to[1] + m((dx * 1.7, 0, -0.004)), 0.0055, 3.5) for dx in (-0.016, -0.006, 0.004, 0.014, 0.024)]
        pieces.append((f"toes_{tag}", f"Toe.{tag}", toes, 0.02, 0.003))
    return pieces


SKULL_CENTRE, SKULL_SCALE, BONE_THICKNESS = V((0, -0.03, 1.47)), 1.22, 1.6


def skull_point(p):
    """Where a point authored on the life-size skull lands on the enlarged one."""
    return SKULL_CENTRE + (V(p) - SKULL_CENTRE) * SKULL_SCALE


def thickened(elements, factor, about=None, scale=1.0):
    """``elements`` with every radius thickened by ``factor`` (positions scaled by ``scale`` about ``about``)."""
    out = []
    for e in elements:
        m = dict(e)
        for key in ("co", "a", "b"):
            if key in m and about is not None:
                m[key] = about + (m[key] - about) * scale
        if "r" in m:
            m["r"] = m["r"] * factor * scale
        if "axes" in m:
            m["axes"] = m["axes"] * factor * scale
        out.append(m)
    return out


def skeleton_parts(J, seed, triangles):
    parts = []
    pieces = []
    for name, bone, els, w, voxel in skeleton_pieces(J):
        if name in ("skull", "mandible"):
            els = thickened(els, 1.0, SKULL_CENTRE, SKULL_SCALE)
        elif name == "ribcage":
            els = thickened(els, 1.35)
        else:
            els = thickened(els, BONE_THICKNESS if name not in ("pelvis",) else 1.0)
        pieces.append((name, bone, els, w, voxel))
    budget = triangles * 0.86
    share = sum(p[3] for p in pieces)
    for k, (name, bone, els, w, voxel) in enumerate(pieces):
        parts.append(sculpted_part(f"skeleton_{name}", els, "bone", voxel, max(60, int(budget * w / share)), bone_detail(seed + 10 * k),
                                   bone=bone))
    # teeth on both jaws
    for jaw, z0, bone in (("upper", 1.452, "Head"), ("lower", 1.43, "Jaw")):
        bm = bmesh.new()
        for k in range(10):
            a = math.radians(-58 + 12.9 * k)
            x, y = 0.05 * math.sin(a), -0.068 - 0.03 * math.cos(a)
            d = -1 if jaw == "upper" else 1
            tube(bm, [skull_point((x, y, z0)), skull_point((x, y - 0.002, z0 + d * 0.016))], [0.0065, 0.0055], 5)
        teeth = mesh_object(f"skeleton_teeth_{jaw}", bm)
        parts.append(modelled_part(teeth.name, teeth, "bone", 1, solid_colour(("#d6c99a", "#5a4a30"), 0.55, seed=seed + 2), bone=bone))
    # cold green lights deep in the eye sockets
    for s, tag in ((1, "L"), (-1, "R")):
        light = sphere(f"skeleton_eyelight_{tag}", skull_point((s * 0.034, -0.08, 1.497)), 0.014, 8, 6)

        def glow_paint(obj):
            n = len(obj.data.vertices)
            paint(obj, np.tile(srgb("#7dff5a"), (n, 1)), 0.4, glow=np.tile(srgb("#8cff6a") * 1.0, (n, 1)))
        parts.append(modelled_part(light.name, light, "smooth", 1, glow_paint, bone="Head"))
    # a frayed loincloth hanging from a rotten belt
    belt = band("skeleton_belt", parts[[p.name for p in parts].index("skeleton_pelvis")].high, (0, 0.02, 0.9), (0, 0, 1), 0.035, 0.008, 20, 0.006, start=(0, -1, 0))
    parts.append(modelled_part("skeleton_belt", belt, "leather", 1, solid_colour(("#3e2c1c", "#1a120a"), 0.8, seed=seed + 3), bone="Hips"))
    for tag, y, d, length in (("front", -0.06, (0, -1, 0), 0.3), ("back", 0.07, (0, 1, 0), 0.26)):
        pel = parts[[p.name for p in parts].index("skeleton_pelvis")].high
        rag = flap(f"skeleton_rag_{tag}", pel, (0, y, 0.88), 0.2, length, d, 5, 5, 0.006, 0.09, seed + (tag == "back"), 0.02)

        def rag_paint(obj, tag=tag):
            co = coords(obj)
            albedo = mix(srgb("#7d6f55"), srgb("#4b4436"), smoothstep(-0.3, 0.5, fractal(co, 12.0, 3, seed + 4)))
            albedo = mix(albedo, srgb("#5a4630"), smoothstep(0.75, 0.55, co[:, 2]) * 0.6)
            paint(obj, albedo, 0.9)
        parts.append(modelled_part(rag.name, rag, "cloth", 1, rag_paint, weights="kilt"))
    parts += skeleton_sword(seed, int(triangles * 0.08))
    return parts


def skeleton_sword(seed, triangles):
    """An old arming sword, the blade pitted with rust and notched, a corroded crossguard, a rotten leather grip."""
    grip, tip = V(SKELETON_SWORD["grip"]), V(SKELETON_SWORD["tip"])
    axis = (tip - grip).normalized()
    flat = axis.cross(Vector((1, 0, 0))).normalized()  # the blade's flat faces sideways
    edge = Vector((1, 0, 0))
    bm = bmesh.new()
    length = (tip - grip).length
    guard = grip + axis * 0.07
    rings = []
    blade_len = length - 0.07
    for i in range(11):
        u = i / 10
        p = guard + axis * (u * blade_len)
        w = 0.024 * (1 - 0.35 * u) * (1 if i < 9 else 0.6) if i < 10 else 0.0008
        nick = 0.007 if i in (3, 6) else 0.0
        th = 0.006 * (1 - 0.5 * u) + 0.001
        ring = [bm.verts.new(p + edge * (w - nick)), bm.verts.new(p + flat * th), bm.verts.new(p - edge * w), bm.verts.new(p - flat * th)]
        rings.append(ring)
    for r0, r1 in zip(rings, rings[1:]):
        for k in range(4):
            bm.faces.new((r0[k], r0[(k + 1) % 4], r1[(k + 1) % 4], r1[k]))
    bm.faces.new(list(reversed(rings[0])))
    bm.faces.new(rings[-1])
    tube(bm, [guard - edge * 0.1, guard - edge * 0.035, guard + edge * 0.035, guard + edge * 0.1], [0.011, 0.014, 0.014, 0.011], 6)
    tube(bm, [grip - axis * 0.1, grip - axis * 0.04, grip + axis * 0.02, grip + axis * 0.066], [0.014, 0.016, 0.016, 0.014], 6)
    tube(bm, [grip - axis * 0.14, grip - axis * 0.1], [0.024, 0.02], 8)
    sword = mesh_object("skeleton_sword", bm)

    def rust(obj):
        co = coords(obj)
        rel = (co - np.array(grip)) @ np.array(axis)
        steel = srgb("#8d8b86")
        r = smoothstep(-0.1, 0.45, fractal(co, 20.0, 4, seed + 5))
        albedo = mix(steel, srgb("#6a3a1c"), r)
        albedo = mix(albedo, srgb("#3a2212"), smoothstep(0.3, 0.7, fractal(co, 45.0, 2, seed + 6)) * r)
        hilt = smoothstep(0.075, 0.06, rel)
        albedo = mix(albedo, mix(srgb("#2c1d12"), srgb("#4a3a2c"), smoothstep(0.02, 0.03, rel) * smoothstep(-0.05, -0.04, rel)), hilt * smoothstep(-0.095, -0.085, rel))
        metal = (1 - r * 0.85) * (1 - hilt * smoothstep(-0.09, -0.085, rel) * smoothstep(0.06, 0.055, rel))
        paint(obj, albedo, 0.35 + 0.5 * r, metal)
    return [modelled_part("skeleton_sword", sword, "metal", 2, rust, bone="Weapon")]


def weapon_bones(grip, tip):
    grip, tip = V(grip), V(tip)
    axis = (tip - grip).normalized()
    return {"Weapon": (grip, grip + axis * 0.25, "Hand.R"), "WeaponTip": (tip, tip + axis * 0.08, "Weapon")}


# ---------------------------------------------------------------- assembly
def build_armature(name, table):
    data = bpy.data.armatures.new(name)
    obj = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(obj)
    select_only([obj], obj)
    bpy.ops.object.mode_set(mode="EDIT")
    made = {}
    pending = list(table)
    while pending:
        for bone in list(pending):
            head, tail, parent = table[bone]
            if parent and parent not in made:
                continue
            eb = data.edit_bones.new(bone)
            eb.head, eb.tail = head, tail
            eb.align_roll(Vector((0, -1, 0)) if abs((tail - head).normalized().y) < 0.9 else Vector((0, 0, 1)))
            if parent:
                eb.parent = made[parent]
            made[bone] = eb
            pending.remove(bone)
    bpy.ops.object.mode_set(mode="OBJECT")
    for pb in obj.pose.bones:
        pb.rotation_mode = "QUATERNION"
    return obj


def weight(parts, armature):
    """Vertex groups on every low part: bone heat for the body, the body's nearest weights for straps and buckles, a
    hip-to-thigh blend for kilt flaps and loincloths, one joint for rigid parts."""
    body = next((p for p in parts if p.weights == "heat"), None)
    rigid_only = {"Weapon", "WeaponTip"}
    if body:
        for name in rigid_only & set(armature.data.bones.keys()):
            armature.data.bones[name].use_deform = False
        select_only([body.low, armature], armature)
        bpy.ops.object.parent_set(type="ARMATURE_AUTO")
        for name in rigid_only & set(armature.data.bones.keys()):
            armature.data.bones[name].use_deform = True
        body.low.modifiers.clear()
        body.low.parent = None
    for part in parts:
        low = part.low
        if part.bone:
            group = low.vertex_groups.new(name=part.bone)
            group.add(range(len(low.data.vertices)), 1.0, "REPLACE")
        elif part.weights == "body":
            # the weights of the nearest body vertices, by inverse distance over the closest four
            from mathutils import kdtree
            tree = kdtree.KDTree(len(body.low.data.vertices))
            for v in body.low.data.vertices:
                tree.insert(v.co, v.index)
            tree.balance()
            names = {g.index: g.name for g in body.low.vertex_groups}
            groups = {}
            for v in low.data.vertices:
                mixed = {}
                found = tree.find_n(v.co, 4)
                total = sum(1 / max(d, 1e-5) for _, _, d in found)
                for _, index, d in found:
                    for g in body.low.data.vertices[index].groups:
                        mixed[names[g.group]] = mixed.get(names[g.group], 0.0) + g.weight / max(d, 1e-5) / total
                for name in sorted(mixed):
                    if name not in groups:
                        groups[name] = low.vertex_groups.get(name) or low.vertex_groups.new(name=name)
                    groups[name].add([v.index], mixed[name], "REPLACE")
        elif part.weights in ("kilt", "kilt-tail"):
            co = coords(low)
            top, bottom = co[:, 2].max(), co[:, 2].min()
            v = np.clip((top - co[:, 2]) / max(top - bottom, 1e-6), 0, 1)
            left = np.clip(0.5 + co[:, 0] / 0.5, 0.2, 0.8)
            hips = low.vertex_groups.new(name="Hips")
            thigh_l = low.vertex_groups.new(name="Thigh.L")
            thigh_r = low.vertex_groups.new(name="Thigh.R")
            for i in range(len(co)):
                legs = 0.65 * v[i] ** 1.5
                hips.add([i], 1 - legs, "REPLACE")
                thigh_l.add([i], legs * left[i], "REPLACE")
                thigh_r.add([i], legs * (1 - left[i]), "REPLACE")


def build_model(monster, arguments):
    """The monster's parts, rig and baked game mesh, bound to the rig; returns (armature, mesh, parts)."""
    seed = SEEDS[monster]
    noise.seed_set(seed)
    spec = SPECS[monster]
    table = rig_table(spec["rig"])
    table.update(spec.get("extra_bones", {}))
    parts = spec["parts"](table, seed, arguments["triangles"])
    armature = build_armature(f"{monster}_rig", table)
    weight(parts, armature)
    unwrap([p.low for p in parts], spec["uvMargin"])
    material = bake(parts, f"greyhaven.monster.{monster}", arguments["textureSize"], arguments["bakeSamples"],
                    spec["cage"], glow=spec.get("glow", False))
    low = join([p.low for p in parts], f"greyhaven.monster.{monster}.mesh")
    low.data.polygons.foreach_set("material_index", [0] * len(low.data.polygons))
    while len(low.data.materials) > 1:
        low.data.materials.pop()
    limit_weights(low)
    low.parent = armature
    mod = low.modifiers.new("Armature", "ARMATURE")
    mod.object = armature
    return armature, low, parts, material


# ---------------------------------------------------------------- posing
# A pose is a dict of channels. Bone channels are (x, y, z) degrees about the armature's axes as they are at rest, at the
# bone's own joint and carried by its parent: +x tips an upward bone forward (an arm or leg backward), +y leans an upward
# bone to the monster's left, +z turns it left. "root" moves the hips (metres, armature axes: +x left, -y front, +z up).
# "foot.L"/"foot.R" move the ankle from its rest place (metres) and "footrot.L"/"footrot.R" turn the foot (degrees);
# the leg is solved to them, the knee bending toward its rest bend carried by the hips.
def euler_q(rot):
    x, y, z = (math.radians(a) for a in rot)
    return Quaternion((0, 0, 1), z) @ Quaternion((0, 1, 0), y) @ Quaternion((1, 0, 0), x)


def frame_q(direction, normal):
    """The rotation whose Y axis is ``direction`` and whose Z axis is as close as possible to ``normal``."""
    y = direction.normalized()
    x = y.cross(normal)
    if x.length < 1e-8:
        x = y.orthogonal()
    x.normalize()
    z = x.cross(y)
    return Matrix((x, y, z)).transposed().to_quaternion()


class Solver:
    def __init__(self, armature):
        self.armature = armature
        bones = armature.data.bones
        self.rest = {b.name: b.matrix_local.copy() for b in bones}
        self.rest_q = {n: m.to_quaternion() for n, m in self.rest.items()}
        self.parent = {b.name: (b.parent.name if b.parent else None) for b in bones}
        self.order = []
        pending = [b.name for b in bones]
        while pending:
            for name in list(pending):
                if self.parent[name] is None or self.parent[name] in self.order:
                    self.order.append(name)
                    pending.remove(name)
        self.legs = [s for s in ("L", "R") if f"Thigh.{s}" in self.rest]
        self._chain_world = {}

    def local(self, name, rot):
        q = self.rest_q[name]
        return q.inverted() @ euler_q(rot) @ q

    def solve(self, pose):
        """Basis (location, quaternion) per bone, and the posed armature-space matrices."""
        posed, basis = {}, {}
        for name in self.order:
            parent = self.parent[name]
            link = self.rest[name] if parent is None else posed[parent] @ self.rest[parent].inverted() @ self.rest[name]
            q = self.local(name, pose.get(name, (0, 0, 0)))
            loc = Vector()
            if parent is None and "root" in pose:
                loc = self.rest_q[name].inverted() @ V(pose["root"])
            if f"loc.{name}" in pose:  # a bone pulled off its joint (the skeleton falling apart)
                loc = loc + link.to_quaternion().inverted() @ V(pose[f"loc.{name}"])
            leg = next((s for s in self.legs if name in (f"Thigh.{s}", f"Shin.{s}", f"Foot.{s}")), None)
            arm = next((s for s in ("L", "R") if (f"hand.{s}" in pose or f"handw.{s}" in pose)
                        and name in (f"UpperArm.{s}", f"Forearm.{s}")), None)
            if leg and name == f"Thigh.{leg}":
                q = self.leg(leg, link, posed, pose)
            elif leg and name == f"Shin.{leg}":
                q = link.to_quaternion().inverted() @ self._shin_world
            elif leg and name == f"Foot.{leg}":
                want = euler_q(pose.get(f"footrot.{leg}", (0, 0, 0))) @ self.rest_q[name]
                q = link.to_quaternion().inverted() @ want
            elif arm and name == f"UpperArm.{arm}":
                q = self.ik_mix(pose, arm, q, self.arm(arm, link, posed, pose))
            elif arm and name == f"Forearm.{arm}":
                q = self.ik_mix(pose, arm, q, link.to_quaternion().inverted() @ self._chain_world[arm])
            elif name.startswith("Hand.") and any(f"{k}.{name[-1]}" in pose for k in ("aim", "aimw", "handrot")):
                q = self.ik_mix(pose, name[-1], q, link.to_quaternion().inverted() @ self.hand(name[-1], pose, posed))
            basis[name] = (loc, q)
            posed[name] = link @ Matrix.Translation(loc) @ q.to_matrix().to_4x4()
        return basis, posed

    def leg(self, side, link, posed, pose):
        thigh, shin, foot = f"Thigh.{side}", f"Shin.{side}", f"Foot.{side}"
        h0, k0, f0 = self.rest[thigh].translation, self.rest[shin].translation, self.rest[foot].translation
        a, b = (k0 - h0).length, (f0 - k0).length
        hip = link.translation
        target = f0 + V(pose.get(f"foot.{side}", (0, 0, 0)))
        span = target - hip
        d = min(max(span.length, abs(a - b) + 1e-4), a + b - 1e-4)
        u = span.normalized()
        hips_rot = posed["Hips"].to_quaternion() @ self.rest_q["Hips"].inverted()
        rest_bend = (k0 - h0) - (f0 - h0).normalized() * (k0 - h0).dot((f0 - h0).normalized())
        if rest_bend.length < 1e-4:
            rest_bend = Vector((0, -1, 0))
        pole = hips_rot @ rest_bend.normalized() + V(pose.get(f"knee.{side}", (0, 0, 0)))
        v = pole - u * pole.dot(u)
        if v.length < 1e-6:
            v = u.orthogonal()
        v.normalize()
        cos_a = max(-1.0, min(1.0, (a * a + d * d - b * b) / (2 * a * d)))
        knee = hip + u * a * cos_a + v * a * math.sqrt(max(0.0, 1 - cos_a * cos_a))
        ankle = hip + u * d
        n0 = (k0 - h0).cross(f0 - k0)
        n = (knee - hip).cross(ankle - knee)
        if n0.length < 1e-6 or n.length < 1e-6:
            n0 = Vector((1, 0, 0))
            n = hips_rot @ n0
        delta_t = frame_q(knee - hip, n) @ frame_q(k0 - h0, n0).inverted()
        delta_s = frame_q(ankle - knee, n) @ frame_q(f0 - k0, n0).inverted()
        self._shin_world = delta_s @ self.rest_q[shin]
        return link.to_quaternion().inverted() @ (delta_t @ self.rest_q[thigh])

    @staticmethod
    def ik_mix(pose, side, fk, ik):
        """``ik.<side>`` (default 1) blends an arm from its FK rotations (0) to its solved targets (1)."""
        w = float(np.clip(pose.get(f"ik.{side}", 1.0), 0, 1))
        if w >= 1:
            return ik
        if fk.dot(ik) < 0:
            ik = -ik
        return fk.slerp(ik, w)

    def arm(self, side, link, posed, pose):
        """Two-bone arm solve: the wrist to ``hand.<side>`` (armature space), the elbow toward ``elbow.<side>``."""
        upper, fore, hand = f"UpperArm.{side}", f"Forearm.{side}", f"Hand.{side}"
        s0, e0, w0 = self.rest[upper].translation, self.rest[fore].translation, self.rest[hand].translation
        a, b = (e0 - s0).length, (w0 - e0).length
        shoulder = link.translation
        carry = posed["Chest"] @ self.rest["Chest"].inverted()
        if f"handw.{side}" in pose:
            target = V(pose[f"handw.{side}"])
        else:
            # space 0: carried by the chest; 1: armature space; between: blended
            w = float(np.clip(pose.get(f"space.{side}", 0.0), 0, 1))
            h = V(pose[f"hand.{side}"])
            target = (carry @ h) * (1 - w) + h * w
        span = target - shoulder
        d = min(max(span.length, abs(a - b) + 1e-4), a + b - 1e-4)
        u = span.normalized()
        sign = 1 if side == "L" else -1
        pole = carry.to_quaternion() @ V(pose.get(f"elbow.{side}", (sign * 0.4, 1.0, -0.3)))
        v = pole - u * pole.dot(u)
        if v.length < 1e-6:
            v = u.orthogonal()
        v.normalize()
        cos_a = max(-1.0, min(1.0, (a * a + d * d - b * b) / (2 * a * d)))
        elbow = shoulder + u * a * cos_a + v * a * math.sqrt(max(0.0, 1 - cos_a * cos_a))
        wrist = shoulder + u * d
        n0 = (e0 - s0).cross(w0 - e0)
        if n0.length < 0.05 * a * b:
            n0 = Vector((sign, 0, 0))
        n = (elbow - shoulder).cross(wrist - elbow)
        if n.length < 1e-6:
            n = Vector((sign, 0, 0))
        delta_u = frame_q(elbow - shoulder, n) @ frame_q(e0 - s0, n0).inverted()
        delta_f = frame_q(wrist - elbow, n) @ frame_q(w0 - e0, n0).inverted()
        self._chain_world[side] = delta_f @ self.rest_q[fore]
        return link.to_quaternion().inverted() @ (delta_u @ self.rest_q[upper])

    def hand(self, side, pose, posed):
        """The hand's armature-space rotation: aimed so the held weapon points along ``aim.<side>`` with its edge toward
        ``edge.<side>``, or turned by ``handrot.<side>`` degrees from its rest; both carried by the chest."""
        hand = f"Hand.{side}"
        carry = (posed["Chest"] @ self.rest["Chest"].inverted()).to_quaternion()
        if f"aimw.{side}" in pose:
            pose = dict(pose)
            pose[f"aim.{side}"] = pose[f"aimw.{side}"]
            carry = Quaternion()
        if f"aim.{side}" in pose and "Weapon" in self.rest:
            w = self.rest["Weapon"].to_quaternion()
            dir0, up0 = w @ Vector((0, 1, 0)), w @ Vector((0, 0, 1))
            space = float(np.clip(pose.get(f"space.{side}", 0.0), 0, 1))
            aim = V(pose[f"aim.{side}"]).normalized()
            up = V(pose.get(f"edge.{side}", tuple(up0))).normalized()
            aim = (carry @ aim) * (1 - space) + aim * space
            up = (carry @ up) * (1 - space) + up * space
            delta = frame_q(aim, up) @ frame_q(dir0, up0).inverted()
            return delta @ self.rest_q[hand]
        return carry @ euler_q(pose.get(f"handrot.{side}", (0, 0, 0))) @ self.rest_q[hand]


def ease(kind, t):
    if kind == "linear":
        return t
    if kind == "in":
        return t * t * t
    if kind == "in2":
        return t * t
    if kind == "out":
        return 1 - (1 - t) ** 3
    if kind == "out2":
        return 1 - (1 - t) ** 2
    if kind == "hold":
        return 0.0
    return t * t * (3 - 2 * t)  # smooth


def as_vec(v):
    return np.array(v, dtype=float)


def keyed(keys, length, loop=False, default_ease="smooth", fill=False):
    """A pose function from ``keys``: [(frame, {channel: value}, ease)] where ease shapes the motion from that key to
    the channel's next key ("smooth", "in", "out", "linear", "hold", "spline"); a loop wraps to its first key. With
    ``fill`` every key is a full pose: a rotation or offset channel it leaves out is zero there (IK targets it leaves
    out still interpolate across it)."""
    if fill:
        sizes = {ch: np.size(as_vec(v)) for entry in keys for ch, v in entry[1].items() if not ch.startswith(TARGETS)}
        keys = [(entry[0], {**{ch: np.zeros(n) for ch, n in sizes.items()}, **entry[1]}, *entry[2:]) for entry in keys]
    channels = {}
    for entry in keys:
        frame, values = entry[0], entry[1]
        kind = entry[2] if len(entry) > 2 else default_ease
        for ch, val in values.items():
            channels.setdefault(ch, []).append((frame, as_vec(val), kind))
    for ch in channels:
        channels[ch].sort(key=lambda k: k[0])
        if loop:
            first = channels[ch][0]
            channels[ch].append((first[0] + length, first[1], first[2]))

    def sample(frame):
        out = {}
        for ch, ks in channels.items():
            if frame <= ks[0][0]:
                out[ch] = ks[0][1]
                continue
            if frame >= ks[-1][0]:
                out[ch] = ks[-1][1]
                continue
            i = max(j for j in range(len(ks)) if ks[j][0] <= frame)
            (f0, v0, kind), (f1, v1, _) = ks[i], ks[i + 1]
            t = (frame - f0) / (f1 - f0)
            if kind == "spline":
                vp = ks[i - 1][1] if i > 0 else (ks[-2][1] if loop else v0)
                vn = ks[i + 2][1] if i + 2 < len(ks) else (ks[1][1] if loop else v1)
                t2, t3 = t * t, t * t * t
                out[ch] = 0.5 * ((2 * v0) + (-vp + v1) * t + (2 * vp - 5 * v0 + 4 * v1 - vn) * t2 + (-vp + 3 * v0 - 3 * v1 + vn) * t3)
            else:
                out[ch] = v0 + (v1 - v0) * ease(kind, t)
        return out
    return sample


TARGETS = ("hand.", "handw.", "aim.", "aimw.", "edge.", "elbow.", "space.", "ik.")


def layered(*fns):
    """Channel-wise sum of pose functions; IK targets (hands, aims, elbows) are not summed: the last layer's wins."""
    def sample(frame):
        out = {}
        for fn in fns:
            for ch, val in fn(frame).items():
                if ch in out and not ch.startswith(TARGETS):
                    out[ch] = out[ch] + as_vec(val)
                else:
                    out[ch] = as_vec(val)
        return out
    return sample


def at(base, changes):
    """A full key pose: ``base`` with ``changes`` replacing its channels."""
    pose = dict(base)
    pose.update(changes)
    return pose


def constant(pose):
    return lambda frame: {k: as_vec(v) for k, v in pose.items()}


def body_mask(mesh):
    """The mesh's vertices that belong to the body, not to a held weapon."""
    group = mesh.vertex_groups.get("Weapon")
    mask = np.ones(len(mesh.data.vertices), dtype=bool)
    if group:
        for v in mesh.data.vertices:
            for g in v.groups:
                if g.group == group.index and g.weight > 0.5:
                    mask[v.index] = False
    return mask


def lowest(mesh, mask):
    evaluated = mesh.evaluated_get(bpy.context.evaluated_depsgraph_get())
    data = evaluated.to_mesh()
    co = np.empty(len(data.vertices) * 3)
    data.vertices.foreach_get("co", co)
    evaluated.to_mesh_clear()
    co = co.reshape(-1, 3)
    return float((co[mask] @ np.array(mesh.matrix_world.to_3x3()).T)[:, 2].min() + mesh.matrix_world.translation.z)


def bake_clip(armature, solver, name, fn, frames, ground=None):
    """Key every frame of ``fn`` on the deform bones as a new action ``name``. With ``ground`` = (mesh, mask, floor),
    a frame whose body (not its weapon) would sink below ``floor`` is lifted whole, feet and all, until it rests on
    it: a fallen body lies on the ground, never in it."""
    action = bpy.data.actions.new(name)
    anim = armature.animation_data or armature.animation_data_create()
    anim.action = action
    slots = getattr(anim, "action_suitable_slots", None)
    if slots:
        anim.action_slot = slots[0]
    previous = {}

    def key(frame, pose):
        basis, _ = solver.solve(pose)
        for pb in armature.pose.bones:
            loc, q = basis[pb.name]
            if pb.name in previous and previous[pb.name].dot(q) < 0:
                q = -q
            previous[pb.name] = q
            pb.location = loc
            pb.rotation_quaternion = q
            pb.keyframe_insert("location", frame=frame)
            pb.keyframe_insert("rotation_quaternion", frame=frame)

    for frame in range(frames + 1):
        key(frame, fn(frame))
    if ground:
        mesh, mask, floor = ground
        scene = bpy.context.scene
        deficits = []
        for frame in range(frames + 1):
            scene.frame_set(frame)
            deficits.append(max(0.0, floor - lowest(mesh, mask)))
        if max(deficits) > 0.002:
            # spread each lift a frame either side so a body never pops up between two frames
            spread = [max(deficits[max(0, f - 1):f + 2]) for f in range(frames + 1)]
            previous.clear()
            for frame in range(frames + 1):
                pose = fn(frame)
                lift = spread[frame]
                if lift > 0.0005:
                    pose = dict(pose)
                    for ch in ("root", "foot.L", "foot.R"):
                        pose[ch] = as_vec(pose.get(ch, (0, 0, 0))) + np.array([0, 0, lift])
                key(frame, pose)
    action.use_fake_user = True
    return action


def gait(frames, stride, duty, lift, bob, sway=0.0, hip_yaw=0.0, chest_yaw=0.0, arm_swing=0.0, elbow=0.0, toe_off=25.0,
         heel=12.0, run=False, width=0.0, bob_lead=0.0, foot=0.25):
    """A looping in-place biped gait: each foot slides back ``stride`` metres over its stance (``duty`` of the cycle)
    and swings forward ``lift`` high; the hips bob (lowest at heel strike walking, at mid-stance running), sway over
    the stance foot and turn with the swinging leg, the chest turns against them and the arms swing against the legs.
    Returns the pose function and the travel speed in m/s."""
    speed = stride / (duty * frames / FPS)

    def sample(frame):
        p = (frame % frames) / frames
        pose = {}
        for side, offset, sign in (("L", 0.0, 1), ("R", 0.5, -1)):
            q = (p + offset) % 1.0
            if q < duty:
                u = q / duty
                y = -stride / 2 + stride * u
                z = 0.0
                pitch = -heel * max(0.0, 1 - u / 0.15) + toe_off * 0.6 * max(0.0, (u - 0.8) / 0.2) ** 2
            else:
                u = (q - duty) / (1 - duty)
                s = u * u * (3 - 2 * u)
                y = stride / 2 - stride * s
                z = lift * math.sin(math.pi * min(1.0, u * 1.1)) ** (0.8 if run else 1.0)
                pitch = toe_off * (1 - u) ** 2 - heel * max(0.0, (u - 0.6) / 0.4)
            # the foot rolls over its toes (toe down) and lands on its heel (toe up): lift the ankle so neither digs in
            z += foot * math.sin(math.radians(max(0.0, pitch))) + 0.3 * foot * math.sin(math.radians(max(0.0, -pitch)))
            pose[f"foot.{side}"] = (sign * width, y, z)
            pose[f"footrot.{side}"] = (pitch, 0, 0)
            pose[f"Toe.{side}"] = (-max(0.0, pitch) * 1.2 if q < duty else 0, 0, 0)
        # hips: bob, sway and turn
        if run:
            z = -bob * math.cos(4 * math.pi * (p - duty / 2 - bob_lead))
        else:
            z = -bob * math.cos(4 * math.pi * (p - bob_lead))
        x = sway * math.cos(2 * math.pi * (p - duty / 2))
        pose["root"] = (x, 0, z - (bob if run else 0))
        yaw = hip_yaw * math.sin(2 * math.pi * p)
        pose["Hips"] = (0, -sway * 40 * math.cos(2 * math.pi * (p - duty / 2)), yaw)
        pose["Chest"] = (0, 0, -chest_yaw * math.sin(2 * math.pi * p))
        swing = arm_swing * math.cos(2 * math.pi * p)
        pose["UpperArm.L"] = (swing, 0, 0)
        pose["UpperArm.R"] = (-swing, 0, 0)
        pose["Forearm.L"] = (-elbow - max(0.0, -swing) * 0.6, 0, 0)
        pose["Forearm.R"] = (-elbow - max(0.0, swing) * 0.6, 0, 0)
        return pose
    return sample, speed


def clip(fn, frames, loop=False, contact=None, speed=None, **extra):
    meta = {"loop": loop, **extra}
    if contact is not None:
        meta["contactFrame"] = contact
    if speed is not None:
        meta["travelSpeed"] = round(speed, 4)
    return {"fn": fn, "frames": frames, "meta": meta}


def side_arm(side, raise_fwd=0.0, out=0.0, twist=0.0, elbow=0.0, wrist=0.0, fingers=0.0):
    """One arm's channels: ``raise_fwd`` lifts it forward (negative swings it back), ``out`` lifts it away from the body,
    ``twist`` turns it outward, ``elbow`` bends it, ``wrist`` flexes the hand forward, ``fingers`` curls them."""
    s = 1 if side == "L" else -1
    return {f"UpperArm.{side}": (-raise_fwd, -s * out, s * twist), f"Forearm.{side}": (-elbow, 0, 0),
            f"Hand.{side}": (-wrist, 0, 0), f"Fingers.{side}": (-fingers, 0, 0)}


def merge(*dicts):
    out = {}
    for d in dicts:
        for k, v in d.items():
            out[k] = tuple(np.add(out[k], v)) if k in out else v
    return out


# the club laid back over the right shoulder, the fist in front of it
OGRE_CARRY = {"hand.R": (-0.66, -0.34, 1.9), "elbow.R": (-0.6, 0.3, -1), "aim.R": (0.08, 0.75, 0.66), "edge.R": (-1, 0, 0), "space.R": 0.0}
OGRE_STANCE = merge({"root": (0, 0.0, -0.05), "Spine": (4, 0, 0), "Chest": (4, 0, 0), "Neck": (-8, 0, 0), "Head": (-6, 0, 0),
                     "foot.L": (0.03, 0, 0), "foot.R": (-0.03, 0, 0)},
                    side_arm("L", 8, 8, 0, 22, 0, 30), OGRE_CARRY)


def arm_rot(side, raise_fwd=0.0, out=0.0, elbow=0.0):
    """Additive FK arm channels (see ``side_arm``)."""
    return {k: v for k, v in side_arm(side, raise_fwd, out, 0, elbow).items() if not k.startswith(("Hand.", "Fingers."))}


def flinch(n, blow, k, step=True):
    """A flinch from a blow on the monster's own ``blow`` side ("left"/"right"): shoved off its feet away from it, the
    body leaning and turning away, the head whipping away and up, the struck arm flung up, the far foot stepping out to
    catch the weight; it peaks at a seventh of ``n`` and settles back into the stance. Additive keys."""
    d = -1 if blow == "left" else 1
    struck, far = ("L", "R") if blow == "left" else ("R", "L")
    p = max(2, round(n / 7))
    zero = {"root": (0, 0, 0), "Hips": (0, 0, 0), "Spine": (0, 0, 0), "Chest": (0, 0, 0), "Neck": (0, 0, 0), "Head": (0, 0, 0),
            f"foot.{far}": (0, 0, 0), f"footrot.{far}": (0, 0, 0), **arm_rot(struck), **arm_rot(far), "Jaw": (0, 0, 0)}
    peak = {"root": (d * 0.07 * k, 0.04 * k, -0.03 * k), "Hips": (0, d * 6, d * 8), "Spine": (-4, d * 4, d * 5),
            "Chest": (-8, d * 8, d * 12), "Neck": (-14, d * 6, d * 24), "Head": (-8, 0, d * 10), "Jaw": (18, 0, 0),
            **arm_rot(struck, 30, 40, 50), **arm_rot(far, -10, 25, 20)}
    keys = [(0, zero, "out"), (p, peak, "smooth")]
    if step:
        keys += [(p + 1, {f"foot.{far}": (d * 0.05 * k, 0.01 * k, 0.07 * k), f"footrot.{far}": (15, 0, 0)}, "in2"),
                 (p + 3, {f"foot.{far}": (d * 0.09 * k, 0.02 * k, 0.0), f"footrot.{far}": (0, 0, 0)}, "smooth"),
                 (round(n * 0.62), {f"foot.{far}": (d * 0.09 * k, 0.02 * k, 0.0)}, "smooth"),
                 (round(n * 0.75), {f"foot.{far}": (d * 0.04 * k, 0.01 * k, 0.06 * k)}, "smooth")]
    keys += [(p + 3, {"root": (d * 0.06 * k, 0.03 * k, -0.04 * k), "Chest": (-4, d * 5, d * 7), "Neck": (-4, 0, d * 10), "Head": (0, 0, d * 4),
                      "Jaw": (6, 0, 0), **arm_rot(struck, 20, 25, 40)}, "smooth"),
             (round(n * 0.55), {"root": (d * 0.03 * k, 0.01 * k, -0.01 * k), "Hips": (0, d * 2, d * 2), "Spine": (0, 0, 0), "Chest": (2, -d * 2, -d * 2),
                                "Neck": (2, 0, -d * 4), "Head": (0, 0, 0), "Jaw": (0, 0, 0), **arm_rot(struck, 5, 5, 10), **arm_rot(far)}, "smooth"),
             (n, zero, "smooth")]
    return keyed(keys, n)


def stagger(n, k):
    """Driven back by a critical blow: the head snaps up and the arms fly out as it is shoved back, it stumbles two steps
    back, slams down onto bent knees, sways shaking its head and steps back to where it stood. Additive keys."""
    f = lambda x: round(n * x)
    zero = {"root": (0, 0, 0), "Hips": (0, 0, 0), "Spine": (0, 0, 0), "Chest": (0, 0, 0), "Neck": (0, 0, 0), "Head": (0, 0, 0), "Jaw": (0, 0, 0),
            "foot.L": (0, 0, 0), "foot.R": (0, 0, 0), "footrot.L": (0, 0, 0), "footrot.R": (0, 0, 0), **arm_rot("L"), **arm_rot("R")}
    keys = [(0, zero, "out"),
            (f(0.1), {"root": (0, 0.12 * k, 0.03 * k), "Hips": (-6, 0, 0), "Spine": (-8, 0, 0), "Chest": (-14, 0, 0), "Neck": (-24, 0, 0), "Head": (-10, 0, 0),
                      "Jaw": (22, 0, 0), **arm_rot("L", 35, 45, 40), **arm_rot("R", 35, 45, 40), "foot.L": (0, 0.06 * k, 0.1 * k), "footrot.L": (10, 0, 0)}, "smooth"),
            (f(0.22), {"root": (0, 0.24 * k, -0.02 * k), "foot.L": (0, 0.26 * k, 0.0), "footrot.L": (0, 0, 0), "foot.R": (0, 0.04 * k, 0.1 * k),
                       "footrot.R": (12, 0, 0), "Chest": (-10, 0, 0), "Neck": (-16, 0, 0)}, "smooth"),
            (f(0.34), {"root": (0, 0.3 * k, -0.13 * k), "foot.R": (0, 0.16 * k, 0.0), "footrot.R": (0, 0, 0), "Hips": (8, 0, 0), "Spine": (10, 0, 0),
                       "Chest": (6, 0, 0), "Neck": (-4, 0, 0), "Head": (6, 0, 0), "Jaw": (8, 0, 0), **arm_rot("L", 10, 30, 30), **arm_rot("R", 10, 30, 30)}, "in2"),
            (f(0.44), {"root": (0.02 * k, 0.29 * k, -0.08 * k), "Neck": (0, 0, 16), "Head": (4, 6, 8), "Hips": (4, 2, 0)}, "smooth"),
            (f(0.54), {"root": (-0.02 * k, 0.29 * k, -0.08 * k), "Neck": (0, 0, -16), "Head": (4, -6, -8), "Hips": (4, -2, 0)}, "smooth"),
            (f(0.63), {"root": (0, 0.26 * k, -0.06 * k), "Neck": (0, 0, 6), "Head": (0, 0, 2), "foot.L": (0, 0.14 * k, 0.09 * k), "footrot.L": (10, 0, 0),
                       "Hips": (2, 0, 0), "Spine": (4, 0, 0), "Chest": (2, 0, 0), **arm_rot("L", 5, 15, 20), **arm_rot("R", 5, 15, 20)}, "smooth"),
            (f(0.74), {"root": (0, 0.12 * k, -0.03 * k), "foot.L": (0, 0, 0), "footrot.L": (0, 0, 0), "foot.R": (0, 0.08 * k, 0.08 * k), "footrot.R": (10, 0, 0),
                       "Neck": (0, 0, 0), "Head": (0, 0, 0)}, "smooth"),
            (f(0.86), {"root": (0, 0.02 * k, -0.02 * k), "foot.R": (0, 0, 0), "footrot.R": (0, 0, 0), "Jaw": (0, 0, 0)}, "smooth"),
            (n, zero, "smooth")]
    return keyed(keys, n)


def knockback(n, k, hips, lie, legs):
    """Thrown down onto its back by a forced move: flung back with the feet leaving the ground, lands flat on its back
    behind its footprint and lies there from a quarter to half the clip, sits up, gathers its feet under itself, rises
    and shakes it off, standing again by about 70 %. ``hips``: its standing hip height; ``lie``: the hips' height when
    it lies; ``legs``: its hip-to-ankle length. Additive keys."""
    f = lambda x: round(n * x)
    back = 0.45 * k
    down = -(hips - lie)
    ankle = (0, back - 0.92 * legs, 0.06 * k)
    zero = {"root": (0, 0, 0), "Hips": (0, 0, 0), "Spine": (0, 0, 0), "Chest": (0, 0, 0), "Neck": (0, 0, 0), "Head": (0, 0, 0), "Jaw": (0, 0, 0),
            "foot.L": (0, 0, 0), "foot.R": (0, 0, 0), "footrot.L": (0, 0, 0), "footrot.R": (0, 0, 0), **arm_rot("L"), **arm_rot("R")}
    lying = {"root": (0, back, down), "Hips": (-84, 0, 0), "Spine": (-2, 0, 0), "Chest": (-4, 0, 0), "Neck": (18, 0, 0), "Head": (8, 0, 0),
             "foot.L": (0.04 * k + ankle[0], ankle[1], ankle[2]), "foot.R": (-0.05 * k, ankle[1] + 0.06 * k, ankle[2] + 0.02 * k),
             "footrot.L": (-70, 0, 8), "footrot.R": (-66, 0, -8), **arm_rot("L", 15, 70, 25), **arm_rot("R", 10, 65, 30), "Jaw": (10, 0, 0)}
    keys = [(0, zero, "out"),
            (f(0.08), {"root": (0, 0.18 * k, 0.06 * k), "Hips": (-22, 0, 0), "Spine": (-8, 0, 0), "Chest": (-14, 0, 0), "Neck": (-26, 0, 0), "Head": (-8, 0, 0),
                       "Jaw": (26, 0, 0), **arm_rot("L", 70, 30, 30), **arm_rot("R", 70, 30, 30),
                       "foot.L": (0, -0.05 * k, 0.2 * k), "foot.R": (0, -0.02 * k, 0.14 * k), "footrot.L": (-20, 0, 0), "footrot.R": (-15, 0, 0)}, "in2"),
            (f(0.2), at(lying, {"root": (0, back * 0.95, down + 0.1 * k), "Neck": (6, 0, 0), "Jaw": (20, 0, 0)}), "out2"),
            (f(0.26), lying, "smooth"),
            (f(0.38), at(lying, {"Neck": (24, 0, 6), "Head": (8, 0, 6), **arm_rot("L", 25, 62, 35)}), "smooth"),
            (f(0.5), at(lying, {"Neck": (20, 0, -4)}), "smooth"),
            (f(0.58), {"root": (0, back * 0.9, down + 0.12 * k), "Hips": (-42, 0, 0), "Spine": (18, 0, 0), "Chest": (16, 0, 0), "Neck": (10, 0, 0), "Head": (0, 0, 0),
                       "foot.L": (0.04 * k, back - 0.55 * legs, 0.0), "foot.R": (-0.05 * k, back - 0.5 * legs, 0.0), "footrot.L": (-30, 0, 0), "footrot.R": (-30, 0, 0),
                       **arm_rot("L", -45, 25, 10), **arm_rot("R", -45, 25, 10), "Jaw": (0, 0, 0)}, "smooth"),
            (f(0.68), {"root": (0, back * 0.55, -0.42 * (hips - lie)), "Hips": (28, 0, 0), "Spine": (14, 0, 0), "Chest": (8, 0, 0), "Neck": (-12, 0, 0),
                       "foot.L": (0.02 * k, back * 0.5, 0.0), "foot.R": (-0.02 * k, back * 0.42, 0.0), "footrot.L": (0, 0, 0), "footrot.R": (0, 0, 0),
                       **arm_rot("L", 30, 20, 30), **arm_rot("R", 30, 20, 30)}, "smooth"),
            (f(0.78), {"root": (0, 0.1 * k, -0.08 * k), "Hips": (8, 0, 0), "Spine": (4, 0, 0), "Chest": (0, 0, 0), "Neck": (0, 0, 12), "Head": (0, 0, 8),
                       "foot.L": (0, 0.08 * k, 0.07 * k), "foot.R": (0, 0.02 * k, 0.0), "footrot.L": (10, 0, 0), **arm_rot("L", 5, 15, 15), **arm_rot("R", 5, 15, 15)}, "smooth"),
            (f(0.86), {"root": (0, 0.03 * k, -0.04 * k), "Neck": (0, 0, -10), "Head": (0, 0, -6), "foot.L": (0, 0, 0), "footrot.L": (0, 0, 0)}, "smooth"),
            (f(0.93), {"Neck": (0, 0, 4), "Head": (0, 0, 2)}, "smooth"),
            (n, zero, "smooth")]
    return keyed(keys, n)


def hit(n, k):
    """A quick jolt back from a blow, head flinching, and back to the stance. Additive keys."""
    zero = {"root": (0, 0, 0), "Chest": (0, 0, 0), "Neck": (0, 0, 0), "Head": (0, 0, 0), "Jaw": (0, 0, 0), "Spine": (0, 0, 0)}
    return keyed([(0, zero, "out"),
                  (2, {"root": (0, 0.06 * k, -0.02 * k), "Spine": (-4, 0, 0), "Chest": (-10, 0, 4), "Neck": (-14, 0, 6), "Head": (-6, 0, 0), "Jaw": (18, 0, 0)}, "smooth"),
                  (round(n * 0.6), {"root": (0, 0.02 * k, -0.01 * k), "Spine": (0, 0, 0), "Chest": (-2, 0, 0), "Neck": (-2, 0, 0), "Head": (0, 0, 0), "Jaw": (4, 0, 0)}, "smooth"),
                  (n, zero, "smooth")], n)


def ogre_clips(ctx=None):
    stance = constant(OGRE_STANCE)
    breathe = keyed([(0, {"Chest": (0, 0, 0), "Shoulder.L": (0, 0, 0), "Shoulder.R": (0, 0, 0), "root": (0, 0, 0), "Jaw": (0, 0, 0)}, "spline"),
                     (24, {"Chest": (-3, 0, 0), "Shoulder.L": (0, -3, 0), "Shoulder.R": (0, 3, 0), "root": (0, 0, 0.012), "Jaw": (4, 0, 0)}, "spline"),
                     (48, {"Chest": (0, 0, 0), "Shoulder.L": (0, 0, 0), "Shoulder.R": (0, 0, 0), "root": (0, 0, 0), "Jaw": (0, 0, 0)}, "spline"),
                     (72, {"Chest": (-3, 0, 0), "Shoulder.L": (0, -3, 0), "Shoulder.R": (0, 3, 0), "root": (0, 0, 0.012), "Jaw": (5, 0, 0)}, "spline")],
                    96, loop=True)
    look = keyed([(0, {"Neck": (0, 0, 0), "Head": (0, 0, 0), "root": (0, 0, 0), "Hips": (0, 0, 0)}, "smooth"),
                  (18, {"Neck": (0, 0, 0), "Head": (0, 0, 0)}, "smooth"),
                  (34, {"Neck": (0, 0, 14), "Head": (-6, 0, 10), "root": (0.025, 0, 0), "Hips": (0, 2, 3)}, "smooth"),
                  (52, {"Neck": (0, 0, 14), "Head": (0, 4, 10)}, "smooth"),
                  (66, {"Neck": (0, 0, -8), "Head": (4, 0, -8), "root": (-0.02, 0, 0), "Hips": (0, -2, -2)}, "smooth"),
                  (84, {"Neck": (0, 0, -8), "Head": (2, 0, -6)}, "smooth")], 96, loop=True)
    walk, speed = gait(36, 0.78, 0.62, 0.15, 0.035, 0.06, 7, 9, 14, 12, toe_off=20, heel=10, foot=0.38)
    walk_body = keyed([(0, {"Spine": (5, 0, 0), "Neck": (-4, 0, 0)}), (9, {"Head": (3, 0, 0)}, "spline"), (18, {"Head": (0, 0, 0)}, "spline"),
                       (27, {"Head": (3, 0, 0)}, "spline")], 36, loop=True)
    run, run_speed = gait(24, 1.15, 0.42, 0.24, 0.06, 0.07, 10, 12, 30, 40, toe_off=30, heel=8, run=True, foot=0.38)
    run_body = constant({"Spine": (12, 0, 0), "Chest": (6, 0, 0), "Neck": (-18, 0, 0), "root": (0, 0.06, -0.06)})
    S = OGRE_STANCE
    k = 1.75
    # Attack_A, the overhead smash (1.67 s, contact 0.917 s): the club swings up off the shoulder, high behind the head as
    # the ogre rears back onto its right foot and steps in with its left; then the whole body folds forward and down
    # behind it and the club head slams into the ground in front, holds, and is hauled back onto the shoulder.
    W = {"space.R": 1.0}
    S0 = at(S, {"space.R": 0.0})
    smash = keyed([
        (0, S0, "smooth"),
        (6, at(S, {**W, "hand.R": (-0.62, -0.14, 2.42), "aim.R": (0.06, 0.55, 0.83), "elbow.R": (-1, 0.2, 0.3), "Chest": (-2, 0, -4), "root": (0, 0.03, -0.04)}), "smooth"),
        (11, at(S, {**W, "hand.R": (-0.5, 0.1, 2.8), "aim.R": (0.05, 0.78, -0.62), "elbow.R": (-1, 0.1, 0.6), "Hips": (-4, 0, -6), "Spine": (-6, 0, -4),
                    "Chest": (-12, 0, -8), "Neck": (2, 0, 6), "root": (-0.02, 0.07, 0.0), **side_arm("L", 55, 30, 0, 35, 0, 40),
                    "foot.L": (0.03, -0.12, 0.13), "footrot.L": (-10, 0, 0), "Jaw": (14, 0, 0)}), "smooth"),
        (14, at(S, {**W, "hand.R": (-0.48, 0.18, 2.86), "aim.R": (0.05, 0.6, -0.8), "elbow.R": (-1, 0.1, 0.6), "Hips": (-5, 0, -6), "Spine": (-7, 0, -4),
                    "Chest": (-14, 0, -8), "Neck": (2, 0, 6), "root": (-0.02, 0.06, 0.01), **side_arm("L", 60, 30, 0, 30, 0, 40),
                    "foot.L": (0.03, -0.32, 0.08), "footrot.L": (-12, 0, 0), "Jaw": (22, 0, 0)}), "in2"),
        (18, at(S, {**W, "hand.R": (-0.42, -0.62, 2.6), "aim.R": (0.02, -0.5, 0.87), "elbow.R": (-1, 0.3, 0.0), "Hips": (2, 0, 2), "Spine": (6, 0, 2),
                    "Chest": (6, 0, 4), "Neck": (-6, 0, -2), "root": (0, -0.08, -0.08), **side_arm("L", 20, 30, 0, 30, 0, 60),
                    "foot.L": (0.03, -0.4, 0.0), "footrot.L": (0, 0, 0), "Jaw": (30, 0, 0)}), "in"),
        (22, at(S, {**W, "hand.R": (-0.32, -1.02, 1.25), "aim.R": (0.0, -0.42, -0.9), "elbow.R": (-1, 0.5, -0.3), "Hips": (12, 0, 6), "Spine": (18, 0, 4),
                    "Chest": (16, 0, 6), "Neck": (-24, 0, -4), "Head": (-8, 0, 0), "root": (0, -0.16, -0.25), **side_arm("L", -35, 30, 0, 40, 0, 70),
                    "foot.L": (0.03, -0.4, 0.0), "footrot.R": (22, 0, 0), "Jaw": (34, 0, 0)}), "out"),
        (24, at(S, {**W, "hand.R": (-0.32, -1.0, 1.3), "aim.R": (0.0, -0.5, -0.86), "elbow.R": (-1, 0.5, -0.3), "Hips": (11, 0, 6), "Spine": (17, 0, 4),
                    "Chest": (15, 0, 6), "Neck": (-22, 0, -4), "Head": (-6, 0, 0), "root": (0, -0.15, -0.22), **side_arm("L", -32, 30, 0, 40, 0, 70),
                    "foot.L": (0.03, -0.4, 0.0), "footrot.R": (20, 0, 0), "Jaw": (26, 0, 0)}), "smooth"),
        (29, at(S, {**W, "hand.R": (-0.33, -1.0, 1.27), "aim.R": (0.0, -0.44, -0.9), "elbow.R": (-1, 0.5, -0.3), "Hips": (12, 0, 6), "Spine": (18, 0, 4),
                    "Chest": (16, 0, 6), "Neck": (-20, 0, -4), "Head": (-4, 0, 0), "root": (0, -0.16, -0.24), **side_arm("L", -30, 30, 0, 40, 0, 70),
                    "foot.L": (0.03, -0.4, 0.0), "footrot.R": (18, 0, 0), "Jaw": (10, 0, 0)}), "smooth"),
        (35, at(S, {**W, "hand.R": (-0.64, -0.55, 1.95), "aim.R": (0.05, 0.15, 0.99), "elbow.R": (-0.8, 0.4, -0.6), "Hips": (4, 0, 2), "Spine": (6, 0, 0),
                    "Chest": (6, 0, 0), "Neck": (-10, 0, 0), "root": (0, -0.08, -0.09), **side_arm("L", 0, 12, 0, 25, 0, 30),
                    "foot.L": (0.03, -0.18, 0.08), "footrot.L": (-8, 0, 0)}), "smooth"),
        (42, S0, "smooth")], 42, fill=True)
    # Attack_B, the shove (1.33 s, contact 0.625 s): the torso winds back to the right with the left arm drawn back, then
    # the ogre steps in on its left foot, twists through its hips and drives the flat of its left hand forward.
    shove = keyed([
        (0, S, "smooth"),
        (8, at(S, {"Hips": (0, 0, 12), "Spine": (-2, 0, 8), "Chest": (-6, 0, 14), "Neck": (0, 0, -16), "root": (-0.03, 0.07, -0.05),
                   **side_arm("L", -35, 25, -10, 95, 10, 20), "Jaw": (12, 0, 0)}), "smooth"),
        (11, at(S, {"Hips": (0, 0, 14), "Spine": (-2, 0, 9), "Chest": (-6, 0, 16), "Neck": (0, 0, -18), "root": (-0.03, 0.06, -0.06),
                    **side_arm("L", -40, 25, -10, 100, 10, 20), "foot.L": (0.03, -0.18, 0.12), "footrot.L": (-10, 0, 0)}), "in2"),
        (15, at(S, {"Hips": (6, 0, -12), "Spine": (10, 0, -8), "Chest": (8, 0, -18), "Neck": (-10, 0, 22), "Head": (-4, 0, 4), "root": (0, -0.2, -0.11),
                    **side_arm("L", 88, -6, -15, 4, -45, 0), "foot.L": (0.04, -0.4, 0.0), "footrot.L": (0, 0, 0), "footrot.R": (24, 0, 0),
                    "Jaw": (26, 0, 0)}), "out"),
        (19, at(S, {"Hips": (5, 0, -10), "Spine": (9, 0, -7), "Chest": (7, 0, -15), "Neck": (-8, 0, 18), "root": (0, -0.18, -0.1),
                    **side_arm("L", 80, -6, -15, 10, -35, 0), "foot.L": (0.04, -0.4, 0.0), "footrot.R": (18, 0, 0), "Jaw": (10, 0, 0)}), "smooth"),
        (26, at(S, {"Hips": (2, 0, -2), "Spine": (4, 0, -2), "Chest": (2, 0, -2), "root": (0, -0.06, -0.06), **side_arm("L", 20, 10, 0, 30, 0, 20),
                    "foot.L": (0.03, -0.15, 0.08), "footrot.L": (-6, 0, 0)}), "smooth"),
        (32, S, "smooth")], 32, fill=True)
    # Attack_C, the stomp (1.25 s, contact 0.667 s): it shifts onto its left leg and hauls its right knee high, roaring,
    # then drives the foot down with its whole weight dropping behind it.
    stomp = keyed([
        (0, S, "smooth"),
        (8, at(S, {"root": (0.08, 0.01, 0.0), "Hips": (-4, 7, 0), "Spine": (-4, -3, 0), "Chest": (-8, -3, 0), "Neck": (-8, 0, 0),
                   "foot.R": (-0.02, -0.12, 0.32), "footrot.R": (-12, 0, 0), **side_arm("L", 25, 55, 0, 40, 0, 70), "Jaw": (12, 0, 0)}), "smooth"),
        (13, at(S, {"root": (0.09, 0.02, 0.04), "Hips": (-6, 8, 0), "Spine": (-5, -4, 0), "Chest": (-10, -4, 0), "Neck": (-12, 0, 0),
                    "foot.R": (-0.02, -0.24, 0.56), "footrot.R": (-16, 0, 0), **side_arm("L", 35, 65, 0, 45, 0, 80), "Jaw": (30, 0, 0)}), "in"),
        (16, at(S, {"root": (0.03, -0.06, -0.2), "Hips": (8, 1, 0), "Spine": (12, 0, 0), "Chest": (10, 0, 0), "Neck": (-20, 0, 0), "Head": (-6, 0, 0),
                    "foot.R": (-0.03, -0.26, 0.0), "footrot.R": (0, 0, 0), **side_arm("L", -10, 30, 0, 40, 0, 80), "Jaw": (34, 0, 0)}), "out"),
        (18, at(S, {"root": (0.03, -0.06, -0.15), "Hips": (7, 1, 0), "Spine": (10, 0, 0), "Chest": (9, 0, 0), "Neck": (-18, 0, 0),
                    "foot.R": (-0.03, -0.26, 0.0), **side_arm("L", -8, 30, 0, 40, 0, 80), "Jaw": (24, 0, 0)}), "smooth"),
        (21, at(S, {"root": (0.03, -0.06, -0.17), "Hips": (7, 1, 0), "Spine": (10, 0, 0), "Chest": (9, 0, 0), "Neck": (-16, 0, 0),
                    "foot.R": (-0.03, -0.26, 0.0), **side_arm("L", -6, 28, 0, 35, 0, 60), "Jaw": (8, 0, 0)}), "smooth"),
        (25, at(S, {"root": (0.01, -0.02, -0.07), "foot.R": (-0.02, -0.12, 0.08), "footrot.R": (-6, 0, 0)}), "smooth"),
        (30, S, "smooth")], 30, fill=True)
    # Alert: a crouch, then it rears up roaring with the club raised and its left fist up, shaking its head.
    alert = keyed([
        (0, S, "smooth"),
        (7, at(S, {"root": (0, 0.0, -0.1), "Spine": (10, 0, 0), "Chest": (10, 0, 0), "Neck": (4, 0, 0), "Head": (4, 0, 0),
                   **side_arm("L", 10, 20, 0, 40, 0, 80)}), "smooth"),
        (14, at(S, {"root": (0, 0.03, 0.02), "Spine": (-8, 0, 0), "Chest": (-14, 0, 0), "Neck": (-16, 0, 0), "Head": (-12, 0, 0), "Jaw": (36, 0, 0),
                    **side_arm("L", 75, 60, 0, 40, 0, 90), "hand.R": (-0.6, -0.25, 2.5), "aim.R": (0.05, 0.25, 0.97), "elbow.R": (-1, 0.3, -0.3)}), "out"),
        (18, at(S, {"root": (0, 0.03, 0.02), "Spine": (-8, 0, 0), "Chest": (-14, 0, 0), "Neck": (-16, 0, 6), "Head": (-12, 4, 6), "Jaw": (30, 0, 0),
                    **side_arm("L", 78, 60, 0, 45, 0, 90), "hand.R": (-0.6, -0.25, 2.55), "aim.R": (0.08, 0.2, 0.97), "elbow.R": (-1, 0.3, -0.3)}), "smooth"),
        (22, at(S, {"root": (0, 0.03, 0.02), "Spine": (-8, 0, 0), "Chest": (-14, 0, 0), "Neck": (-16, 0, -6), "Head": (-12, -4, -6), "Jaw": (36, 0, 0),
                    **side_arm("L", 75, 60, 0, 40, 0, 90), "hand.R": (-0.6, -0.25, 2.5), "aim.R": (0.05, 0.25, 0.97), "elbow.R": (-1, 0.3, -0.3)}), "smooth"),
        (28, at(S, {"root": (0, 0.0, -0.03), "Neck": (-10, 0, 0), "Jaw": (10, 0, 0), **side_arm("L", 25, 25, 0, 30, 0, 70)}), "smooth"),
        (36, S, "smooth")], 36, fill=True)
    # Death: a jolt, the club arm drops, it staggers back a step, its knees buckle and it pitches forward onto its face.
    prone = at(S, {"root": (0, -0.72, -0.8), "Hips": (68, 0, 0), "Spine": (-6, 0, 0), "Chest": (-8, 0, 0), "Neck": (-30, 0, 40), "Head": (-12, 0, 10),
                   "foot.L": (0.06, 0.14, -0.04), "foot.R": (-0.08, 0.16, -0.04), "footrot.L": (95, 0, 5), "footrot.R": (95, 0, -5),
                   "space.R": 1.0, "hand.R": (-0.95, -1.45, 0.2), "aim.R": (-0.55, -0.83, 0.05), "elbow.R": (-1, 0.0, 1.0),
                   **side_arm("L", 40, 60, 0, 30, 0, 10), "Jaw": (20, 0, 0)})
    death = keyed([
        (0, S, "smooth"),
        (4, at(S, {"root": (0, 0.07, 0.0), "Chest": (-12, 0, 6), "Neck": (-20, 0, 8), "Jaw": (30, 0, 0)}), "smooth"),
        (11, at(S, {"root": (0, 0.14, -0.05), "Chest": (-6, 0, 4), "Neck": (-8, 0, 4), "Jaw": (22, 0, 0), "foot.L": (0.03, 0.14, 0.1), "footrot.L": (10, 0, 0),
                    "hand.R": (-0.8, -0.2, 1.35), "aim.R": (0.0, -0.55, -0.83), "elbow.R": (-1, 0.5, 0), **side_arm("L", 5, 20, 0, 15, 0, 20)}), "smooth"),
        (15, at(S, {"root": (0, 0.18, -0.08), "Chest": (-4, 0, 0), "foot.L": (0.03, 0.22, 0.0), "footrot.L": (0, 0, 0),
                    "hand.R": (-0.85, -0.1, 1.2), "aim.R": (0.0, -0.45, -0.88), "elbow.R": (-1, 0.5, 0)}), "smooth"),
        (22, at(S, {"root": (0, 0.16, -0.6), "Hips": (6, 0, 0), "Spine": (6, 0, 0), "Chest": (4, 0, 0), "Neck": (6, 0, 0), "Head": (6, 0, 0), "Jaw": (12, 0, 0),
                    "foot.L": (0.03, 0.66, -0.04), "foot.R": (-0.03, 0.6, -0.04), "footrot.L": (70, 0, 0), "footrot.R": (70, 0, 0),
                    "hand.R": (-0.85, -0.15, 1.3), "aim.R": (-0.2, -0.3, -0.93), "elbow.R": (-1, 0.5, 0), **side_arm("L", 0, 20, 0, 10, 0, 20)}), "in2"),
        (31, at(S, {"root": (0, -0.12, -0.66), "Hips": (48, 0, 0), "Spine": (10, 0, 0), "Chest": (6, 0, 0), "Neck": (-20, 0, 0), "Head": (-10, 0, 0),
                    "foot.L": (0.03, 0.62, 0.02), "foot.R": (-0.03, 0.56, 0.02), "footrot.L": (80, 0, 0), "footrot.R": (80, 0, 0),
                    "hand.R": (-0.9, -0.7, 1.75), "aim.R": (-0.4, -0.6, -0.7), "elbow.R": (-1, 0.5, 0), **side_arm("L", 70, 30, 0, 20, 0, 10)}), "in"),
        (37, at(prone, {"root": (0, -0.72, -0.7), "Hips": (66, 0, 0), "Neck": (-26, 0, 36), "Jaw": (18, 0, 0)}), "out"),
        (41, at(prone, {"root": (0, -0.72, -0.76), "Hips": (69, 0, 0), "Jaw": (20, 0, 0)}), "smooth"),
        (48, prone, "smooth")],
        48, fill=True)
    return {
        "Stance": clip(stance, 1),
        "Idle": clip(layered(stance, breathe, look), 96, loop=True),
        "Walk": clip(layered(stance, walk, walk_body), 36, loop=True, speed=speed),
        "Run": clip(layered(stance, run, run_body), 24, loop=True, speed=run_speed),
        "Alert": clip(alert, 36),
        "Attack_A": clip(smash, 42, contact=22, strike="WeaponTip"),
        "Attack_B": clip(shove, 32, contact=15, strike="Hand.L"),
        "Attack_C": clip(stomp, 30, contact=16, strike="Foot.R"),
        "Hit": clip(layered(stance, hit(10, k)), 10),
        "hit_flinch_left": clip(layered(stance, flinch(16, "left", k)), 16),
        "hit_flinch_right": clip(layered(stance, flinch(16, "right", k)), 16),
        "hit_stagger": clip(layered(stance, stagger(26, k)), 26),
        "hit_knockback": clip(layered(stance, knockback(36, k, 1.12, 0.46, 0.96)), 36),
        "Death": clip(death, 48),
    }


def blend(a, b, t):
    """Full poses ``a`` and ``b`` mixed ``t`` of the way to ``b`` (channels missing from one count as zero; IK targets
    take whichever pose has them, ``b`` past halfway)."""
    out = {}
    for ch in set(a) | set(b):
        if ch.startswith(TARGETS):
            out[ch] = (b if (ch in b and (t >= 0.5 or ch not in a)) else a)[ch]
            continue
        va, vb = as_vec(a.get(ch, np.zeros(np.size(as_vec(b.get(ch, 0)))))), as_vec(b.get(ch, np.zeros(np.size(as_vec(a.get(ch, 0))))))
        out[ch] = va + (vb - va) * t
    return out


MIREFIN_STANCE = merge({"root": (0, 0.0, -0.02), "Spine": (6, 0, 0), "Chest": (8, 0, 0), "Neck": (-14, 0, 0), "Head": (-10, 0, 0), "Jaw": (6, 0, 0),
                        "Tail": (12, 0, 0), "Tail2": (8, 0, 0), "foot.L": (0.02, 0, 0), "foot.R": (-0.02, 0, 0)},
                       side_arm("L", 18, 14, 0, 34, 0, 22), side_arm("R", 18, 14, 0, 34, 0, 22))


def mirefin_clips(ctx=None):
    S = MIREFIN_STANCE
    stance = constant(S)
    k = 1.0
    idle = keyed([
        (0, {"Chest": (0, 0, 0), "Jaw": (0, 0, 0), "root": (0, 0, 0), "Neck": (0, 0, 0), "Head": (0, 0, 0), "Tail": (0, 0, 0), "Tail2": (0, 0, 0)}, "spline"),
        (12, {"Chest": (-3, 0, 0), "Jaw": (10, 0, 0), "root": (0, 0, 0.008), "Tail": (0, 0, 8), "Tail2": (0, 0, -10)}, "spline"),
        (20, {"Neck": (0, 0, 0), "Head": (0, 0, 0)}, "hold"),
        (22, {"Neck": (-4, 0, 22), "Head": (0, 6, 10)}, "smooth"),  # a sudden fish-like turn of the head
        (24, {"Chest": (0, 0, 0), "Jaw": (0, 0, 0), "root": (0, 0, 0), "Tail": (0, 0, -8), "Tail2": (0, 0, 10)}, "spline"),
        (34, {"Neck": (-4, 0, 22), "Head": (0, 6, 10)}, "smooth"),
        (36, {"Chest": (-3, 0, 0), "Jaw": (12, 0, 0), "root": (0, 0, 0.008), "Tail": (0, 0, 8), "Tail2": (0, 0, -10)}, "spline"),
        (38, {"Neck": (0, 0, -4), "Head": (0, -4, -6)}, "smooth"),
        (48, {"Chest": (0, 0, 0), "Jaw": (0, 0, 0), "root": (0, 0, 0), "Tail": (0, 0, -8), "Tail2": (0, 0, 10)}, "spline"),
        (52, {"Neck": (0, 0, -4), "Head": (0, -4, -6)}, "hold"),
        (54, {"Neck": (2, 0, -20), "Head": (4, -4, -8)}, "smooth"),
        (60, {"Chest": (-3, 0, 0), "Jaw": (8, 0, 0), "root": (0, 0, 0.008), "Tail": (0, 0, 8), "Tail2": (0, 0, -10)}, "spline"),
        (64, {"Neck": (2, 0, -20), "Head": (4, -4, -8)}, "smooth"),
        (70, {"Neck": (0, 0, 0), "Head": (0, 0, 0)}, "smooth")], 72, loop=True)
    walk, speed = gait(32, 0.52, 0.6, 0.1, 0.02, 0.035, 9, 11, 22, 30, toe_off=25, heel=10, foot=0.34)
    walk_body = keyed([(0, {"Spine": (8, 0, 0), "Tail": (0, 0, 10), "Tail2": (0, 0, -8), "Head": (0, 0, -3)}, "spline"),
                       (16, {"Tail": (0, 0, -10), "Tail2": (0, 0, 8), "Head": (0, 0, 3)}, "spline")], 32, loop=True)
    run, run_speed = gait(16, 0.86, 0.38, 0.16, 0.04, 0.03, 12, 14, 38, 55, toe_off=30, heel=8, run=True, foot=0.34)
    run_body = layered(constant({"Hips": (16, 0, 0), "Spine": (12, 0, 0), "Chest": (6, 0, 0), "Neck": (-30, 0, 0), "Head": (-6, 0, 0),
                                 "root": (0, 0.03, -0.05), "Jaw": (14, 0, 0)}),
                       keyed([(0, {"Tail": (0, 0, 14), "Tail2": (0, 0, -12)}, "spline"), (8, {"Tail": (0, 0, -14), "Tail2": (0, 0, 12)}, "spline")], 16, loop=True))
    # Attack_A, the claw rake (0.75 s, contact 0.333 s): it coils to its right with the right claw cocked high behind,
    # then twists through its hips and rakes the claw down across its front, stepping in.
    r4 = at(S, {"Hips": (0, 0, -10), "Spine": (-4, 0, -10), "Chest": (-6, 0, -22), "Neck": (-8, 0, 24), "root": (-0.02, 0.05, -0.03), "Jaw": (28, 0, 0),
                **side_arm("R", 125, 45, 20, 70, -20, -25), **side_arm("L", 45, 10, 0, 30, 0, 20), "Tail": (12, 0, 14)})
    r8 = at(S, {"Hips": (6, 0, 12), "Spine": (12, 0, 10), "Chest": (10, 0, 28), "Neck": (-18, 0, -24), "root": (0.0, -0.13, -0.08), "Jaw": (34, 0, 0),
                **side_arm("R", 48, -18, 10, 18, 20, 40), **side_arm("L", -10, 25, 0, 40, 0, 20), "foot.R": (-0.02, -0.18, 0.0),
                "Tail": (12, 0, -18)})
    rake = keyed([
        (0, S, "smooth"),
        (4, r4, "in2"),
        (6, at(blend(r4, r8, 0.4), {"foot.R": (-0.02, -0.08, 0.07), "footrot.R": (-10, 0, 0)}), "in"),
        (8, r8, "out"),
        (11, at(S, {"Hips": (6, 0, 14), "Spine": (12, 0, 12), "Chest": (10, 0, 34), "Neck": (-18, 0, -28), "root": (0.0, -0.14, -0.09), "Jaw": (18, 0, 0),
                    **side_arm("R", 20, -28, 10, 18, 25, 50), **side_arm("L", -12, 25, 0, 40, 0, 20), "foot.R": (-0.02, -0.18, 0.0),
                    "Tail": (12, 0, -20)}), "smooth"),
        (15, at(S, {"root": (0.0, -0.06, -0.04), "foot.R": (-0.02, -0.08, 0.06), "Chest": (4, 0, 8)}), "smooth"),
        (18, S, "smooth")], 18, fill=True)
    # Attack_B, the lunging bite (1.0 s, contact 0.542 s): it sinks back, head up and claws drawn back, springs forward
    # with the jaw gaping and both claws reaching, and snaps the jaw shut on the catch, then worries it and lets go.
    bite = keyed([
        (0, S, "smooth"),
        (7, at(S, {"root": (0, 0.08, -0.13), "Hips": (12, 0, 0), "Spine": (10, 0, 0), "Neck": (-26, 0, 0), "Head": (-6, 0, 0), "Jaw": (14, 0, 0),
                   **side_arm("L", -25, 30, 0, 75, 0, -20), **side_arm("R", -25, 30, 0, 75, 0, -20), "Tail": (20, 0, 0)}), "in2"),
        (10, at(S, {"root": (0, -0.12, 0.0), "Hips": (24, 0, 0), "Spine": (8, 0, 0), "Neck": (-30, 0, 0), "Head": (-8, 0, 0), "Jaw": (58, 0, 0),
                    **side_arm("L", 95, 28, 0, 16, -10, -35), **side_arm("R", 95, 28, 0, 16, -10, -35), "foot.L": (0.0, -0.2, 0.12), "footrot.L": (-15, 0, 0),
                    "Tail": (-6, 0, 0)}), "in"),
        (13, at(S, {"root": (0, -0.3, -0.1), "Hips": (22, 0, 0), "Spine": (10, 0, 0), "Neck": (-14, 0, 0), "Head": (8, 0, 0), "Jaw": (0, 0, 0),
                    **side_arm("L", 70, 2, 0, 42, 10, 60), **side_arm("R", 70, 2, 0, 42, 10, 60), "foot.L": (0.0, -0.32, 0.0), "foot.R": (0.0, -0.05, 0.0),
                    "footrot.R": (25, 0, 0), "Tail": (6, 0, 0)}), "out"),
        (16, at(S, {"root": (0, -0.29, -0.11), "Hips": (22, 0, 0), "Spine": (10, 0, 0), "Neck": (-12, 0, -10), "Head": (8, 0, 16), "Jaw": (4, 0, 0),
                    **side_arm("L", 66, 2, 0, 46, 10, 60), **side_arm("R", 66, 2, 0, 46, 10, 60), "foot.L": (0.0, -0.32, 0.0), "foot.R": (0.0, -0.05, 0.0),
                    "footrot.R": (20, 0, 0), "Tail": (6, 0, 10)}), "smooth"),
        (19, at(S, {"root": (0, -0.27, -0.1), "Hips": (20, 0, 0), "Spine": (9, 0, 0), "Neck": (-12, 0, 10), "Head": (8, 0, -16), "Jaw": (10, 0, 0),
                    **side_arm("L", 50, 10, 0, 40, 0, 30), **side_arm("R", 50, 10, 0, 40, 0, 30), "foot.L": (0.0, -0.32, 0.0), "foot.R": (0.0, -0.05, 0.0),
                    "Tail": (6, 0, -10)}), "smooth"),
        (21, at(S, {"root": (0, -0.12, -0.05), "foot.L": (0.02, -0.14, 0.07), "Hips": (8, 0, 0)}), "smooth"),
        (24, S, "smooth")], 24, fill=True)
    alert = keyed([
        (0, S, "smooth"),
        (6, at(S, {"root": (0, 0.03, 0.06), "Hips": (-8, 0, 0), "Spine": (-12, 0, 0), "Chest": (-12, 0, 0), "Neck": (-16, 0, 0), "Head": (-6, 0, 0),
                   "Jaw": (62, 0, 0), **side_arm("L", 35, 75, 0, 45, -15, -35), **side_arm("R", 35, 75, 0, 45, -15, -35), "Tail": (30, 0, 0)}), "out"),
        (9, at(S, {"root": (0.01, 0.03, 0.06), "Hips": (-8, 0, 0), "Spine": (-12, 0, 0), "Chest": (-12, 1, 0), "Neck": (-16, 0, 4), "Head": (-6, 0, 0),
                   "Jaw": (55, 0, 0), **side_arm("L", 37, 77, 0, 45, -15, -35), **side_arm("R", 33, 73, 0, 45, -15, -35), "Tail": (30, 0, 8)}), "smooth"),
        (12, at(S, {"root": (-0.01, 0.03, 0.06), "Hips": (-8, 0, 0), "Spine": (-12, 0, 0), "Chest": (-12, -1, 0), "Neck": (-16, 0, -4), "Head": (-6, 0, 0),
                    "Jaw": (62, 0, 0), **side_arm("L", 33, 73, 0, 45, -15, -35), **side_arm("R", 37, 77, 0, 45, -15, -35), "Tail": (30, 0, -8)}), "smooth"),
        (15, at(S, {"root": (0.0, 0.03, 0.06), "Hips": (-8, 0, 0), "Spine": (-12, 0, 0), "Chest": (-12, 0, 0), "Neck": (-16, 0, 0), "Head": (-6, 0, 0),
                    "Jaw": (58, 0, 0), **side_arm("L", 35, 75, 0, 45, -15, -35), **side_arm("R", 35, 75, 0, 45, -15, -35), "Tail": (30, 0, 0)}), "smooth"),
        (24, S, "smooth")], 24, fill=True)
    on_back = {"root": (0, 0.4, -(0.78 - 0.17)), "Hips": (-82, 0, 0), "Spine": (-4, 0, 0), "Chest": (-4, 0, 0), "Neck": (14, 0, 30), "Head": (6, 0, 20),
               "Jaw": (40, 0, 0), "Tail": (-30, 0, 0), "foot.L": (0.06, 0.4 - 0.6, 0.06), "foot.R": (-0.05, 0.4 - 0.55, 0.08),
               "footrot.L": (-70, 0, 10), "footrot.R": (-60, 0, -10), **side_arm("L", 20, 75, 0, 40, 0, 30), **side_arm("R", 30, 70, 0, 60, 0, 40)}
    death = keyed([
        (0, S, "smooth"),
        (4, at(S, {"root": (0, 0.06, 0.02), "Chest": (-16, 0, 6), "Neck": (-24, 0, 10), "Jaw": (60, 0, 0), **side_arm("L", 60, 40, 0, 60, 0, 40),
                   **side_arm("R", 50, 40, 0, 70, 0, 40)}), "smooth"),
        (9, at(S, {"root": (0, 0.14, -0.04), "Chest": (6, 0, -10), "Neck": (-4, 0, -14), "Jaw": (30, 0, 0), "foot.R": (0, 0.14, 0.08), "footrot.R": (10, 0, 0),
                   **side_arm("L", 70, 20, 0, 90, 0, 60), **side_arm("R", 60, 20, 0, 90, 0, 60)}), "smooth"),
        (13, at(S, {"root": (0, 0.2, -0.12), "foot.R": (0, 0.2, 0.0), "Hips": (-20, 0, 0), "Chest": (-8, 0, 0), "Neck": (-20, 0, 0), "Jaw": (50, 0, 0),
                    **side_arm("L", 50, 40, 0, 40, 0, 20), **side_arm("R", 50, 40, 0, 40, 0, 20)}), "in2"),
        (19, at(on_back, {"root": (0, 0.36, -0.5), "Neck": (0, 0, 0), "Head": (0, 0, 0), "Jaw": (30, 0, 0)}), "out2"),
        (22, on_back, "smooth"),
        (24, at(on_back, {"Chest": (-10, 0, 0), **side_arm("L", 30, 70, 0, 60, 0, 60)}), "smooth"),
        (26, on_back, "smooth"),
        (30, at(on_back, {"Jaw": (34, 0, 0)}), "smooth")], 30, fill=True)
    return {
        "Stance": clip(stance, 1),
        "Idle": clip(layered(stance, idle), 72, loop=True),
        "Walk": clip(layered(stance, walk, walk_body), 32, loop=True, speed=speed),
        "Run": clip(layered(stance, run, run_body), 16, loop=True, speed=run_speed),
        "Alert": clip(alert, 24),
        "Attack_A": clip(rake, 18, contact=8, strike="Fingers.R"),
        "Attack_B": clip(bite, 24, contact=13, strike="Jaw"),
        "Hit": clip(layered(stance, hit(8, k)), 8),
        "hit_flinch_left": clip(layered(stance, flinch(14, "left", k)), 14),
        "hit_flinch_right": clip(layered(stance, flinch(14, "right", k)), 14),
        "hit_stagger": clip(layered(stance, stagger(22, k)), 22),
        "hit_knockback": clip(layered(stance, knockback(30, k, 0.78, 0.17, 0.66)), 30),
        "Death": clip(death, 30),
    }


SKELETON_STANCE = merge({"root": (0, 0.0, -0.02), "Spine": (4, 0, 0), "Chest": (3, 0, 0), "Neck": (-4, 0, 0), "Head": (-6, 4, 10), "Jaw": (6, 0, 0),
                         "foot.L": (0.02, 0, 0), "foot.R": (-0.02, -0.04, 0)},
                        side_arm("L", 6, 10, 0, 18, 0, 20), side_arm("R", 32, 10, 0, 42, -10, 0))


def settle(ctx, pose, order):
    """``pose`` with each listed bone lowered (or raised) onto the ground in turn, parents first, by a ``loc.<bone>``
    offset: a heap of loose bones resting on the floor."""
    pose = dict(pose)
    for bone in order:
        low = ctx["lowest"](pose).get(bone)
        if low is None:
            continue
        drop = low - 0.004
        pose[f"loc.{bone}"] = as_vec(pose.get(f"loc.{bone}", (0, 0, 0))) - np.array([0, 0, drop])
    return pose


def skeleton_clips(ctx=None):
    S = SKELETON_STANCE
    stance = constant(S)
    k = 0.95
    idle = keyed([
        (0, {"root": (0, 0, 0), "Head": (0, 0, 0), "Jaw": (0, 0, 0), "Chest": (0, 0, 0), "Hips": (0, 0, 0)}, "smooth"),
        (10, {"Head": (0, 0, 0)}, "hold"),
        (11, {"Head": (6, -8, -14)}, "smooth"),  # a jerk of the skull
        (14, {"root": (0.015, 0, 0), "Hips": (0, 2, 0), "Chest": (2, -2, 0)}, "smooth"),
        (20, {"Head": (6, -8, -14)}, "smooth"),
        (26, {"Jaw": (0, 0, 0)}, "linear"), (28, {"Jaw": (14, 0, 0)}, "linear"), (30, {"Jaw": (0, 0, 0)}, "linear"),
        (32, {"Jaw": (14, 0, 0)}, "linear"), (34, {"Jaw": (0, 0, 0)}, "linear"),  # teeth chattering
        (30, {"Head": (0, 0, 0)}, "smooth"),
        (34, {"root": (-0.015, 0, 0), "Hips": (0, -2, 0), "Chest": (0, 2, 0)}, "smooth"),
        (48, {"root": (0, 0, 0), "Head": (0, 0, 0), "Jaw": (0, 0, 0), "Chest": (0, 0, 0), "Hips": (0, 0, 0)}, "smooth")], 48, loop=True)
    walk, speed = gait(28, 0.5, 0.6, 0.1, 0.015, 0.03, 6, 8, 16, 20, toe_off=18, heel=8, foot=0.2)
    walk_body = keyed([(0, {"Head": (0, 0, 4), "Spine": (4, 0, 0)}, "spline"), (14, {"Head": (0, 0, -4)}, "spline")], 28, loop=True)
    run, run_speed = gait(18, 0.82, 0.4, 0.15, 0.03, 0.03, 10, 12, 30, 40, toe_off=26, heel=8, run=True, foot=0.2)
    run_body = constant({"Spine": (12, 0, 0), "Chest": (6, 0, 0), "Neck": (-12, 0, 0), "root": (0, 0.03, -0.04)})
    W = {"space.R": 1.0, "ik.R": 1.0}
    S0 = at(S, {"space.R": 1.0, "ik.R": 0.0, "hand.R": (-0.24, -0.2, 0.92), "aim.R": (0.0, -0.7, -0.7), "elbow.R": (-1, 0.5, -0.5)})
    # Attack_A, the diagonal slash (0.875 s, contact 0.458 s): the sword drawn up over the right shoulder as the torso
    # winds right, then cut down and across to the front left with a step in, and back to guard.
    slash = keyed([
        (0, S0, "smooth"),
        (6, at(S, {**W, "hand.R": (-0.26, 0.02, 1.58), "aim.R": (-0.25, 0.45, 0.86), "elbow.R": (-1, 0.2, -0.3), "Hips": (0, 0, -8), "Chest": (-4, 0, -22),
                   "Spine": (-3, 0, -8), "Neck": (0, 0, 20), "root": (0.01, 0.03, -0.02), "Jaw": (20, 0, 0), **side_arm("L", 30, 20, 0, 40, 0, 20)}), "smooth"),
        (8, at(S, {**W, "hand.R": (-0.25, 0.06, 1.62), "aim.R": (-0.2, 0.55, 0.81), "elbow.R": (-1, 0.2, -0.3), "Hips": (0, 0, -10), "Chest": (-5, 0, -25),
                   "Spine": (-3, 0, -9), "Neck": (0, 0, 22), "root": (0.01, 0.04, -0.02), "Jaw": (24, 0, 0), **side_arm("L", 34, 22, 0, 40, 0, 20),
                   "foot.R": (-0.02, -0.08, 0.07), "footrot.R": (-8, 0, 0)}), "in"),
        (11, at(S, {**W, "hand.R": (0.06, -0.48, 0.98), "aim.R": (0.62, -0.62, -0.48), "elbow.R": (-0.6, 0.3, -1), "Hips": (6, 0, 12), "Chest": (8, 0, 26),
                    "Spine": (8, 0, 10), "Neck": (-8, 0, -24), "root": (0.0, -0.12, -0.08), "Jaw": (30, 0, 0), **side_arm("L", -20, 25, 0, 30, 0, 20),
                    "foot.R": (-0.02, -0.22, 0.0)}), "out"),
        (14, at(S, {**W, "hand.R": (0.14, -0.36, 0.86), "aim.R": (0.72, -0.4, -0.56), "elbow.R": (-0.6, 0.3, -1), "Hips": (6, 0, 14), "Chest": (8, 0, 30),
                    "Spine": (8, 0, 12), "Neck": (-8, 0, -26), "root": (0.0, -0.12, -0.09), "Jaw": (10, 0, 0), **side_arm("L", -22, 25, 0, 30, 0, 20),
                    "foot.R": (-0.02, -0.22, 0.0)}), "smooth"),
        (18, at(S, {"root": (0, -0.04, -0.04), "foot.R": (-0.02, -0.1, 0.05)}), "smooth"),
        (21, S0, "smooth")], 21, fill=True)
    # Attack_B, the thrust (0.917 s, contact 0.5 s): the sword drawn back at the hip, then a lunge on the right foot
    # driving the point straight ahead, held, and drawn back.
    t7 = at(S, {**W, "hand.R": (-0.24, 0.18, 1.08), "aim.R": (0.08, -0.99, 0.08), "elbow.R": (-0.6, 1, -0.3), "Hips": (0, 0, -14), "Chest": (-2, 0, -14),
                "Neck": (0, 0, 22), "root": (0.0, 0.07, -0.06), "Jaw": (16, 0, 0), **side_arm("L", 50, 25, 0, 40, 0, 20)})
    thrust = keyed([
        (0, S0, "smooth"),
        (7, t7, "in2"),
        (10, at(t7, {"root": (0.0, -0.06, -0.08), "foot.R": (-0.02, -0.18, 0.08), "footrot.R": (-10, 0, 0)}), "in"),
        (12, at(S, {**W, "hand.R": (-0.12, -0.66, 1.12), "aim.R": (0.04, -1.0, -0.02), "elbow.R": (-1, 0.4, -0.4), "Hips": (8, 0, 10), "Chest": (6, 0, 12),
                    "Spine": (6, 0, 4), "Neck": (-10, 0, -18), "root": (0.0, -0.2, -0.12), "Jaw": (30, 0, 0), **side_arm("L", -35, 25, 0, 20, 0, 20),
                    "foot.R": (-0.02, -0.34, 0.0), "footrot.L": (24, 0, 0)}), "out"),
        (15, at(S, {**W, "hand.R": (-0.12, -0.64, 1.12), "aim.R": (0.04, -1.0, -0.02), "elbow.R": (-1, 0.4, -0.4), "Hips": (8, 0, 10), "Chest": (6, 0, 12),
                    "Spine": (6, 0, 4), "Neck": (-10, 0, -18), "root": (0.0, -0.2, -0.12), "Jaw": (10, 0, 0), **side_arm("L", -35, 25, 0, 20, 0, 20),
                    "foot.R": (-0.02, -0.34, 0.0), "footrot.L": (20, 0, 0)}), "smooth"),
        (19, at(S, {"root": (0, -0.06, -0.04), "foot.R": (-0.02, -0.14, 0.06)}), "smooth"),
        (22, S0, "smooth")], 22, fill=True)
    alert = keyed([
        (0, S0, "smooth"),
        (6, at(S, {**W, "hand.R": (-0.25, -0.35, 1.32), "aim.R": (0.0, -0.66, 0.75), "elbow.R": (-1, 0.5, -0.5), "Head": (-14, 10, 16), "Jaw": (30, 0, 0),
                   "Chest": (-6, 0, 0), **side_arm("L", 20, 30, 0, 50, 0, 40)}), "out"),
        (8, at(S, {**W, "hand.R": (-0.25, -0.35, 1.32), "aim.R": (0.0, -0.66, 0.75), "elbow.R": (-1, 0.5, -0.5), "Head": (-14, -10, -16), "Jaw": (4, 0, 0),
                   "Chest": (-6, 0, 0), **side_arm("L", 20, 30, 0, 50, 0, 40)}), "hold"),
        (10, at(S, {**W, "hand.R": (-0.25, -0.35, 1.32), "aim.R": (0.0, -0.66, 0.75), "elbow.R": (-1, 0.5, -0.5), "Head": (-14, 10, 16), "Jaw": (30, 0, 0),
                    "Chest": (-6, 0, 0), **side_arm("L", 20, 30, 0, 50, 0, 40)}), "hold"),
        (13, at(S, {**W, "hand.R": (-0.25, -0.35, 1.32), "aim.R": (0.0, -0.66, 0.75), "elbow.R": (-1, 0.5, -0.5), "Head": (-10, 0, 0), "Jaw": (34, 0, 0),
                    "Chest": (-6, 0, 0), **side_arm("L", 20, 30, 0, 50, 0, 40)}), "smooth"),
        (24, S0, "smooth")], 24, fill=True)
    # Death: struck apart, the knees give, the bones collapse into a heap on the ground, the jaw falls loose and the
    # skull drops last, bounces once and rolls to a stop. Raise is the same played backwards: the heap assembles itself.
    heap0 = at(S0, {"root": (0, -0.04, -0.6), "Hips": (24, 0, 10), "Spine": (38, 12, 0), "Chest": (32, -12, 18), "Neck": (30, 0, 0), "Head": (50, 30, 70),
                    "Jaw": (30, 0, 0), "loc.Jaw": (0.02, -0.05, -0.06), "foot.L": (0.24, -0.5, 0.0), "foot.R": (-0.22, -0.46, 0.0), "knee.L": (1.5, 0, 0),
                    "knee.R": (-1.5, 0, 0), "footrot.L": (-40, 0, 40), "footrot.R": (-40, 0, -40),
                    **side_arm("L", -10, 70, 0, 40, 0, 40), **side_arm("R", 20, 60, 0, 20, 0, 0), "loc.Head": (0.1, -0.2, 0.0)})
    order = ["Hips", "Spine", "Chest", "Shoulder.L", "Shoulder.R", "UpperArm.L", "UpperArm.R", "Forearm.L", "Forearm.R", "Hand.L", "Hand.R",
             "Neck", "Head", "Jaw"]
    heap = settle(ctx, heap0, order) if ctx else heap0
    falling = blend(S0, heap, 0.55)
    skull_up = at(heap, {"loc.Head": as_vec(heap.get("loc.Head", (0, 0, 0))) + np.array([0.0, 0.0, 0.14]), "Head": (35, 30, 55),
                         "loc.Jaw": as_vec(heap.get("loc.Jaw", (0, 0, 0))) + np.array([0, 0, 0.1])})
    skull_mid = at(heap, {"loc.Head": as_vec(heap.get("loc.Head", (0, 0, 0))) + np.array([0.02, 0.03, 0.05]), "Head": (62, 32, 80)})
    death_keys = [
        (0, S0, "smooth"),
        (4, at(S0, {"root": (0, 0.05, 0.0), "Chest": (-10, 0, 8), "Head": (-24, 0, 24), "Jaw": (34, 0, 0)}), "smooth"),
        (9, at(S0, {"root": (0, 0.03, -0.26), "Hips": (8, 0, 4), "Spine": (10, 4, 0), "Chest": (6, 0, 6), "Head": (-10, 10, 20), "Jaw": (20, 0, 0),
                    "foot.L": (0.06, -0.06, 0.0), "foot.R": (-0.06, -0.08, 0.0)}), "in2"),
        (14, at(falling, {"loc.Head": (0.04, -0.06, 0.12), "Head": (10, 10, 20)}), "in"),
        (18, at(heap, {"loc.Head": as_vec(heap.get("loc.Head", (0, 0, 0))) + np.array([0, 0, 0.2]), "Head": (20, 20, 40),
                       "loc.Jaw": as_vec(heap.get("loc.Jaw", (0, 0, 0))) + np.array([0, 0, 0.15])}), "in"),
        (21, at(heap, {"Head": (30, 25, 50)}), "out"),
        (24, skull_up, "in"),
        (27, skull_mid, "out"),
        (31, heap, "smooth"),
        (36, heap, "smooth")]
    death = keyed(death_keys, 36, fill=True)
    raise_fn = lambda frame: death(36 - frame)
    return {
        "Stance": clip(stance, 1),
        "Raise": clip(raise_fn, 36),
        "Idle": clip(layered(stance, idle), 48, loop=True),
        "Walk": clip(layered(stance, walk, walk_body), 28, loop=True, speed=speed),
        "Run": clip(layered(stance, run, run_body), 18, loop=True, speed=run_speed),
        "Alert": clip(alert, 24),
        "Attack_A": clip(slash, 21, contact=11, strike="WeaponTip"),
        "Attack_B": clip(thrust, 22, contact=12, strike="WeaponTip"),
        "Hit": clip(layered(stance, hit(8, k)), 8),
        "hit_flinch_left": clip(layered(stance, flinch(13, "left", k)), 13),
        "hit_flinch_right": clip(layered(stance, flinch(13, "right", k)), 13),
        "hit_stagger": clip(layered(stance, stagger(20, k)), 20),
        "hit_knockback": clip(layered(stance, knockback(28, k, 0.86, 0.12, 0.77)), 28),
        "Death": clip(death, 36),
    }


CLIPS = {"hill-ogre": ogre_clips, "mirefin-lurker": mirefin_clips, "skeleton": skeleton_clips}


SPECS = {
    "hill-ogre": {"rig": OGRE_RIG, "sculpt": ogre_sculpt, "extra_bones": weapon_bones(OGRE_CLUB["grip"], OGRE_CLUB["tip"]), "parts": ogre_parts,
                  "uvMargin": 0.006, "cage": 0.02, "height": 2.8},
    "mirefin-lurker": {"rig": MIREFIN_RIG, "sculpt": mirefin_sculpt, "parts": mirefin_parts, "uvMargin": 0.006, "cage": 0.012,
                       "height": 1.6},
    "skeleton": {"rig": SKELETON_RIG, "sculpt": None, "extra_bones": weapon_bones(SKELETON_SWORD["grip"], SKELETON_SWORD["tip"]),
                 "parts": skeleton_parts, "uvMargin": 0.005, "cage": 0.006, "height": 1.6, "glow": True},
}


# ---------------------------------------------------------------- clips, export and measurement
ONE_SHOT = ("Raise", "Alert", "Attack_A", "Attack_B", "Attack_C", "Hit", "hit_flinch_left", "hit_flinch_right", "hit_stagger",
            "hit_knockback", "Death")


def dominant_bones(mesh):
    """Each vertex's most-weighted joint."""
    names = {g.index: g.name for g in mesh.vertex_groups}
    out = []
    for v in mesh.data.vertices:
        best = max(v.groups, key=lambda g: g.weight, default=None)
        out.append(names[best.group] if best else None)
    return np.array(out, dtype=object)


def apply_pose(armature, solver, pose):
    basis, _ = solver.solve(pose)
    for pb in armature.pose.bones:
        pb.location, pb.rotation_quaternion = basis[pb.name]
    bpy.context.view_layer.update()


def deformed(mesh):
    evaluated = mesh.evaluated_get(bpy.context.evaluated_depsgraph_get())
    data = evaluated.to_mesh()
    co = np.empty(len(data.vertices) * 3)
    data.vertices.foreach_get("co", co)
    evaluated.to_mesh_clear()
    m = np.array(mesh.matrix_world)
    co = co.reshape(-1, 3)
    return co @ m[:3, :3].T + m[:3, 3]


def animate(monster, armature, mesh):
    """Bake the monster's clips (``CLIPS``); one-shot clips keep the body on or above the idle floor."""
    solver = Solver(armature)
    mask = body_mask(mesh)
    owners = dominant_bones(mesh)
    anim = armature.animation_data or armature.animation_data_create()

    def lowest_by_bone(pose):
        apply_pose(armature, solver, pose)
        co = deformed(mesh)
        return {bone: float(co[owners == bone][:, 2].min()) for bone in set(owners) if bone}

    clips = CLIPS[monster]({"lowest": lowest_by_bone})
    anim.action = None
    apply_pose(armature, solver, clips["Stance"]["fn"](0))
    floor = float(deformed(mesh)[mask][:, 2].min()) - 0.01
    actions, meta = {}, {}
    for name, c in clips.items():
        if name == "Stance":
            continue
        actions[name] = bake_clip(armature, solver, name, c["fn"], c["frames"], None if c["meta"]["loop"] else (mesh, mask, floor))
        meta[name] = dict(c["meta"], frames=c["frames"])
    return actions, meta, mask


def clip_measures(armature, mesh, actions, mask, floor):
    """Per clip: how far the body sinks below the idle floor at worst (metres) and the frame."""
    scene = bpy.context.scene
    out = {}
    for name, action in actions.items():
        slot_for(armature, action)
        start, end = (int(round(v)) for v in action.frame_range)
        worst, at_frame = 0.0, start
        for frame in range(start, end + 1):
            scene.frame_set(frame)
            sink = floor - float(deformed(mesh)[mask][:, 2].min())
            if sink > worst:
                worst, at_frame = sink, frame
        out[name] = {"sinkMetres": round(worst, 4), "sinkFrame": at_frame}
    return out


def slot_for(owner, action):
    anim = owner.animation_data or owner.animation_data_create()
    anim.action = action
    slots = getattr(anim, "action_suitable_slots", None)
    if slots:
        anim.action_slot = slots[0]


def generate(output_path, arguments, inputs):
    validate(arguments, inputs)
    use_tools(inputs.load_source("bake"))
    monster = arguments["monster"]
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.fps, scene.render.fps_base = FPS, 1.0
    armature, mesh, parts, material = build_model(monster, arguments)
    for part in parts:
        if part.high.name in bpy.data.objects:
            bpy.data.objects.remove(part.high, do_unlink=True)
    actions, meta, mask = animate(monster, armature, mesh)
    # the root node: the centre of the idle footprint on the ground, the monster facing glTF +Z
    root = bpy.data.objects.new(f"greyhaven.monster.{monster}", None)
    scene.collection.objects.link(root)
    armature.parent = root
    slot_for(armature, actions["Idle"])
    scene.frame_set(0)
    co = deformed(mesh)[mask]
    low, high = co.min(0), co.max(0)
    # scaled to its Greyhaven height (mmorpg's content box), measured on the idle body without its weapon
    scale = SPECS[monster]["height"] / float(high[2] - low[2])
    root.scale = (scale, scale, scale)
    root.location = Vector((-(low[0] + high[0]) / 2, -(low[1] + high[1]) / 2, -low[2])) * scale
    for m in meta.values():
        if "travelSpeed" in m:
            m["travelSpeed"] = round(m["travelSpeed"] * scale, 4)
    bpy.context.view_layer.update()
    co = deformed(mesh)[mask]
    low, high = co.min(0), co.max(0)
    whole = deformed(mesh)
    measures = clip_measures(armature, mesh, actions, mask, float(low[2]))
    # walk travel check: the body's horizontal centre must stay put over the walk cycle
    slot_for(armature, actions["Walk"])
    centres = []
    for frame in (0, meta["Walk"]["frames"]):
        scene.frame_set(frame)
        c = deformed(mesh)[mask]
        centres.append((c.min(0) + c.max(0)) / 2)
    travel = float(np.linalg.norm((centres[1] - centres[0])[:2]))
    # where the striking part is when the blow lands: the weapon's tip, or the tip of the claw, jaw, hand or foot
    strike_at = {}
    for name, m in meta.items():
        if "contactFrame" in m:
            slot_for(armature, actions[name])
            scene.frame_set(m["contactFrame"])
            pb = armature.pose.bones[m["strike"]]
            p = armature.matrix_world @ (pb.head if m["strike"] == "WeaponTip" else pb.tail)
            strike_at[name] = [round(p.x, 4), round(p.z, 4), round(-p.y, 4)]
    slot_for(armature, actions["Idle"])
    scene.frame_set(0)
    for action in list(bpy.data.actions):
        if action.name not in actions:
            bpy.data.actions.remove(action)
    bpy.ops.object.select_all(action="DESELECT")
    for obj in [root, *root.children_recursive]:
        obj.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True,
        export_yup=True, export_texcoords=True, export_normals=True, export_tangents=False,
        export_animations=True, export_animation_mode="ACTIONS", export_force_sampling=True, export_frame_step=1,
        export_optimize_animation_size=False, export_optimize_animation_keep_anim_armature=True,
        export_skins=True, export_morph=False, export_cameras=False, export_lights=False, export_extras=False)
    gltf = lambda v: [round(float(v[0]), 5), round(float(v[2]), 5), round(float(-v[1]), 5)]
    return {
        "recipe": "monsters-v1", "monster": monster, "root": root.name, "armature": armature.name,
        "joints": len(armature.data.bones), "jointNames": [b.name for b in armature.data.bones],
        "triangles": sum(len(p.vertices) - 2 for p in mesh.data.polygons), "material": material.name, "scale": round(scale, 6),
        "textureSize": arguments["textureSize"],
        "idleBounds": {"min": gltf((low[0], high[1], low[2])), "max": gltf((high[0], low[1], high[2]))},
        "idleBoundsWithWeapon": {"min": gltf((whole.min(0)[0], whole.max(0)[1], whole.min(0)[2])),
                                 "max": gltf((whole.max(0)[0], whole.min(0)[1], whole.max(0)[2]))},
        "clips": {name: {"frames": m["frames"], "fps": FPS, "loop": m["loop"],
                         **({"contactSeconds": round(m["contactFrame"] / FPS, 5)} if "contactFrame" in m else {}),
                         **({"strike": m["strike"]} if "strike" in m else {}),
                         **({"travelSpeed": m["travelSpeed"]} if "travelSpeed" in m else {}),
                         **({"strikeAtContact": strike_at[name]} if name in strike_at else {}),
                         **measures[name]}
                  for name, m in meta.items()},
        "walkTravel": round(travel, 4),
    }
