"""The baked bodies of Greyhaven's marsh lurker, giant spider and river crayfish and the doe's painted coat (#968).

``wildlife.py`` declares this file as its Python input ``sculpts``, the shared skinned bake (``skinned_bake.py``, #1324) as
``bake`` and the monsters recipe (``monsters.py``, #971), whose metaball and tube tools shape the bake sources, as
``monsters`` (``use_tools``). Every beast follows docs/kit-standard.md#creatures-and-characters: a simple game mesh whose
triangles serve the outline and the bending, one material and one atlas, the detail in its colour, normal and packed maps.
The rigs stay ``wildlife.py``'s: every part is modelled round the joints it is handed (Blender axes: +X forward, +Y the
animal's left, +Z up) and bound to those bones.

- The marsh lurker's game mesh is one skin of rings along its bones (``Skin``), its legs grown out of openings in the
  flanks. An original metaball sculpt of a broad-headed swamp salamander is only the surface it is fitted to and baked from.
- The spider is fitted the same way to the CC0 Quaternius *Easy Enemy* spider, each leg laid along the rig's leg. Its
  bristles are painted and displaced on that source and reach the game only in the maps.
- The crayfish is original, no CC0 one being catalogued: a hard shell of lofted plates, one per segment, each built twice:
  finely as the bake source, with its knobs, spines and teeth, and coarsely as the game mesh.
- The doe keeps her CC0 Quaternius mesh and weights and gains a painted red-brown coat (the source ships her white).
"""
import math

import bmesh
import bpy
import numpy as np
from mathutils import Vector, noise
from mathutils.bvhtree import BVHTree

TOOLS = ("V", "ball", "ellipsoid", "capsule", "limb", "coords", "normals", "displace", "curvature", "fractal", "cells", "smoothstep",
         "seg_distance", "mix", "srgb", "paint", "Part", "metaball_mesh", "remesh", "modelled_part", "mesh_object", "tube", "sphere",
         "eye_detail", "solid_colour", "duplicate", "apply_modifier", "high_material", "triangulate", "unwrap", "pack_shelves", "bake", "join",
         "limit_weights", "occlusion", "baked_light")
SEEDS = {"marsh-lurker": 9681, "spider": 9682, "river-crayfish": 9683, "doe": 9684}
ATLAS = 512  # texels a side: about four times what the game camera resolves on a beast 1.4 m long
SAMPLES = 8


def use_tools(tools):
    """Bind the shared bake and the monsters recipe's sculpting tools (one dict of both modules) into this module."""
    globals().update({name: tools[name] for name in TOOLS})


# ---------------------------------------------------------------- shared

def both(elements):
    """Metaball ``elements`` and their mirror images across the XZ plane."""
    out = []
    for e in elements:
        m = dict(e)
        for k in ("co", "a", "b"):
            if k in m:
                m[k] = Vector((m[k].x, -m[k].y, m[k].z))
        if "rot" in m:
            m["rot"] = (-m["rot"][0], m["rot"][1], -m["rot"][2])
        out.append(m)
    return elements + out


def along_axis(a, b):
    """``n`` points' share of the way from ``a`` to ``b`` (0..1), as a function of their coordinates."""
    a, b = np.array(a, dtype=float), np.array(b, dtype=float)
    d = b - a
    return lambda co: np.clip(((co - a) @ d) / (d @ d), 0, 1)


def segment_weights(co, influences, power=6, keep=3):
    """Smooth weights (n, bones) from ``influences`` (bone, a, b, radius at a, radius at b): each point leans toward the
    bones whose segment it lies closest to relative to the body's thickness there."""
    weights = np.zeros((len(co), len(influences)))
    for i, (_, a, b, ra, rb) in enumerate(influences):
        t = along_axis(a, b)(co)
        weights[:, i] = np.maximum(seg_distance(co, a, b) / (ra + t * (rb - ra)), 0.05) ** -power
    if keep < len(influences):
        cut = np.sort(weights, axis=1)[:, -keep][:, None]
        weights = np.where(weights >= cut, weights, 0.0)
    weights /= weights.sum(axis=1, keepdims=True)
    weights = np.where(weights < 0.02, 0.0, weights)
    return weights / weights.sum(axis=1, keepdims=True)


def bind(obj, weights):
    """Give ``obj`` its vertex groups: a bone's name, or [(bone, per-vertex weight), ...]."""
    if isinstance(weights, str):
        weights = [(weights, np.ones(len(obj.data.vertices)))]
    for bone, values in weights:
        group = obj.vertex_groups.get(bone) or obj.vertex_groups.new(name=bone)
        for i in np.nonzero(values)[0]:
            group.add([int(i)], float(values[i]), "REPLACE")


def loft(bm, points, ovals, around=12, up=(0, 0, 1)):
    """A closed skin through an oval at each of ``points``: (half width, height above, height below, squareness), the
    height along ``up`` and the width across it. Squareness 2 is an ellipse, more is boxier."""
    rings = []
    for i, p in enumerate(points):
        t = (V(points[min(i + 1, len(points) - 1)]) - V(points[max(i - 1, 0)])).normalized()
        side = V(up).cross(t).normalized()
        rise = t.cross(side)
        w, above, below, n = ovals[i]
        ring = []
        for k in range(around):
            a = 2 * math.pi * k / around
            c, s = math.cos(a), math.sin(a)
            x = math.copysign(abs(c) ** (2 / n), c) * w
            y = math.copysign(abs(s) ** (2 / n), s) * (above if s > 0 else below)
            ring.append(bm.verts.new(V(p) + side * x + rise * y))
        rings.append(ring)
    for r0, r1 in zip(rings, rings[1:]):
        for k in range(around):
            bm.faces.new((r0[k], r0[(k + 1) % around], r1[(k + 1) % around], r1[k]))
    for ring, p in ((rings[0], points[0]), (rings[-1], points[-1])):
        centre = bm.verts.new(V(p))
        for k in range(around):
            bm.faces.new((ring[k], ring[(k + 1) % around], centre))


def solid(name, *builders):
    """One mesh object from ``builders``, each adding closed pieces to the bmesh it is given."""
    bm = bmesh.new()
    for build in builders:
        build(bm)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    return mesh_object(name, bm)


def spike(bm, base, tip, radius, segments=5):
    tube(bm, [V(base), V(base).lerp(V(tip), 0.45), V(tip)], [radius, radius * 0.62, radius * 0.06], segments)


# ---------------------------------------------------------------- the game mesh

def surface(obj):
    """What ``fitted`` casts at: ``obj``'s own faces."""
    return BVHTree.FromPolygons([v.co.copy() for v in obj.data.vertices], [tuple(p.vertices) for p in obj.data.polygons])


def tangents(points):
    """The way a polyline runs at each of its points, halfway between its two spans at a bend."""
    spans = [(b - a).normalized() for a, b in zip(points, points[1:])]
    return [spans[0], *((a + b).normalized() for a, b in zip(spans, spans[1:])), spans[-1]]


def frames(points, first):
    """At each point of a polyline, ``first`` carried along it without a twist, and the direction a quarter turn on."""
    out, before = [], None
    for t in tangents(points):
        if before is not None:
            first = before.rotation_difference(t) @ first
        first = (first - t * first.dot(t)).normalized()
        out.append((first, t.cross(first)))
        before = t
    return out


def fitted(tree, points, first, ovals, around):
    """Rings of ``around`` points round each of ``points``, fitted to ``tree``'s surface: a ray leaves the point in each
    direction and stops at the surface, or at one and a half times its oval (half height along ``first``, half width)."""
    rings = []
    for p, (rise, side), (h, w) in zip(points, frames(points, first), ovals):
        ring = []
        for k in range(around):
            a = 2 * math.pi * k / around
            aim = rise * (math.cos(a) * h) + side * (math.sin(a) * w)
            hit = tree.ray_cast(p, aim.normalized(), aim.length * 1.5)
            ring.append(hit[0] if hit[0] else p + aim)
        rings.append(ring)
    return rings


def cloud(obj, levels=2):
    """Points all over ``obj``'s surface, not only at its vertices."""
    copy = apply_modifier(duplicate(obj, f"{obj.name}_cloud"), "SUBSURF", levels=levels, render_levels=levels, subdivision_type="SIMPLE")
    out = coords(copy)
    mesh = copy.data
    bpy.data.objects.remove(copy, do_unlink=True)
    bpy.data.meshes.remove(mesh)
    return out


def middle(co, point, along, slab, reach):
    """The middle of the shape ``co`` where a limb crosses ``point``: its points within ``slab`` of the plane across
    ``along`` and ``reach`` of the point, so a ring's rays start inside a limb that wanders off its bone."""
    off = co - np.array(point)
    near = co[(np.abs(off @ np.array(along)) < slab) & (np.linalg.norm(off, axis=1) < reach)]
    return V((near.min(0) + near.max(0)) / 2) if len(near) > 3 else point


class Skin:
    """A game mesh of rings along bones, unwrapped as it is built: each ``strip`` is one island, cut along ``seam``."""

    def __init__(self):
        self.bm = bmesh.new()
        self.layer = self.bm.loops.layers.uv.verify()
        self.chart = 0
        self.held = []  # per vertex its bones and their shares, where the builder names them

    def ring(self, points, weights=None):
        """New vertices at ``points``; ``weights`` holds each one's bones ({name: share})."""
        self.held += weights or [None] * len(points)
        return [self.bm.verts.new(p) for p in points]

    def face(self, corners, uvs):
        face = self.bm.faces.new(corners)
        for loop, uv in zip(face.loops, uvs):
            loop[self.layer].uv = uv

    def strip(self, rows, seam=0, skip=()):
        """Quads between ``rows``, rings of equally many vertices or a single vertex; ``skip`` ((row, corner), ...) stay open."""
        self.chart += 1
        count = max(len(row) for row in rows)
        order = [(seam + k) % count for k in range(count + 1)]
        middles = [sum((v.co for v in row), Vector()) / len(row) for row in rows]
        run, uv = 0.0, []
        for r, row in enumerate(rows):
            run += (middles[r] - middles[r - 1]).length if r else 0.0
            arc = [0.0]
            for a, b in zip(order, order[1:]):
                arc.append(arc[-1] + ((row[b].co - row[a].co).length if len(row) > 1 else 0.0))
            uv.append([(self.chart * 10 + run, v - arc[-1] / 2) for v in arc])
        for r in range(len(rows) - 1):
            for i, (a, b) in enumerate(zip(order, order[1:])):
                if (r, a) in skip:
                    continue
                corners = [(rows[r], a, uv[r][i]), (rows[r], b, uv[r][i + 1]), (rows[r + 1], b, uv[r + 1][i + 1]), (rows[r + 1], a, uv[r + 1][i])]
                if len(rows[r]) == 1:
                    corners = corners[1:]
                elif len(rows[r + 1]) == 1:
                    corners = corners[:3]
                self.face([row[k % len(row)] for row, k, _ in corners], [at for _, _, at in corners])

    def fan(self, ring, tip):
        """Close ``ring`` at the point ``tip``, which moves with the ring's first vertex, as an island of its own seen from outside."""
        self.chart += 1
        middle = sum((v.co for v in ring), Vector()) / len(ring)
        self.bm.verts.index_update()
        hub = self.ring([tip], [self.held[ring[0].index]])[0]
        x = (ring[0].co - middle).normalized()
        normal = sum(((a.co - middle).cross(b.co - middle) for a, b in zip(ring, ring[1:] + ring[:1])), Vector()).normalized()
        flat = lambda v: (self.chart * 10 + (v.co - middle).dot(x), (v.co - middle).dot(normal.cross(x)))
        for a, b in zip(ring, ring[1:] + ring[:1]):
            self.face((a, b, hub), (flat(a), flat(b), flat(hub)))

    def object(self, name, outward=True):
        """The mesh, bound where the builder named the bones. Its faces are turned outward; an open sheet is not
        ``outward`` and keeps the sides its builder gave it."""
        if outward:
            bmesh.ops.recalc_face_normals(self.bm, faces=self.bm.faces[:])
        obj = mesh_object(name, self.bm)
        bones = sorted({bone for held in self.held if held for bone in held})
        bind(obj, [(bone, np.array([(held or {}).get(bone, 0.0) for held in self.held])) for bone in bones])
        return obj


def baked_part(name, high, low, kind):
    """A part whose painted source ``high`` was built apart from its game mesh ``low``."""
    for p in (*high.data.polygons, *low.data.polygons):
        p.use_smooth = True
    triangulate(low)
    high.data.materials.clear()
    high.data.materials.append(high_material(f"{name}_bake", kind))
    return Part(name, high, low, kind, sculpted=True)


def dense(obj, subdivisions, detail):
    """``obj`` as a bake source: subdivided on its own surface, displaced and painted by ``detail``."""
    if subdivisions:
        apply_modifier(obj, "SUBSURF", levels=subdivisions, render_levels=subdivisions, subdivision_type="SIMPLE")
    detail(obj)
    return obj


def assemble(parts, name, obj, cage=0.02, margin=0.006, size=ATLAS, occlusion=False):
    """Pack ``parts`` into one atlas (unwrapping those without UVs), bake their sources onto it and make them ``obj``'s mesh,
    which keeps its rig. ``occlusion`` packs the openness their paint stored."""
    lows = [p.low for p in parts]
    for low in lows:
        if not low.data.uv_layers:
            unwrap([low], margin)
    pack_shelves(lows, margin)
    material = bake(parts, name, size, SAMPLES, cage, occlusion=occlusion)
    for p in parts:
        bpy.data.objects.remove(p.high, do_unlink=True)
    low = join(lows, f"{name}.mesh")
    low.data.polygons.foreach_set("material_index", [0] * len(low.data.polygons))
    low.data.materials.clear()
    low.data.materials.append(material)
    limit_weights(low)
    names = [g.name for g in low.vertex_groups]
    obj.vertex_groups.clear()
    for group in names:
        obj.vertex_groups.new(name=group)
    old, obj.data = obj.data, low.data
    obj.data.name = obj.name
    bpy.data.objects.remove(low, do_unlink=True)
    bpy.data.meshes.remove(old)
    return obj


# ---------------------------------------------------------------- marsh lurker

def lurker_sculpt(legs):
    """The bake source's metaballs: what the game mesh only suggests (warts aside) is here, down to the toes."""
    side = [
        ellipsoid((0.44, 0.075, 0.2), (0.1, 0.07, 0.045)),  # the skull's broad cheeks
        ball((0.425, 0.092, 0.242), 0.034, 2.5),  # eye turret
        ellipsoid((0.385, 0.075, 0.248), (0.07, 0.022, 0.016), (0, 8, -12), 3.0),  # brow, running back to the neck
        ball((0.605, 0.04, 0.218), 0.013, 3.0),  # nostril
        ellipsoid((0.3, 0.115, 0.185), (0.045, 0.03, 0.04), (0, 0, 20), 3.0),  # the gills' root
    ]
    for leg, (_, attach, knee, foot) in legs.items():
        if leg[1] != "L":
            continue
        fore = leg[0] == "F"
        side += [ellipsoid((attach.x, 0.1, 0.17), (0.06 if fore else 0.075, 0.05, 0.05))]
        side += limb([V((attach.x, 0.1, 0.17)), attach.lerp(knee, 0.6), knee], [0.05, 0.04, 0.032])
        side += [ball(knee, 0.033)]
        side += limb([knee, knee.lerp(foot, 0.5), foot + V((0, 0, 0.022))], [0.036, 0.031, 0.022])
        side += [ellipsoid(foot + V((0.012, 0.012, 0.013)), (0.04, 0.034, 0.013), (0, 0, 40))]
        for angle in lurker_toes(leg):
            tip = lurker_toe(foot, angle)
            side += [capsule(foot + V((0.01, 0.01, 0.013)), tip, 0.0085, 3.0)]
        side += [ellipsoid(foot + V((0.03 if fore else 0.022, 0.026, 0.008)), (0.045, 0.045, 0.0055), (0, 0, 0), 3.0)]  # webbing
    body = [
        ellipsoid((0.02, 0, 0.17), (0.26, 0.13, 0.08)),  # barrel, low and broad
        ellipsoid((0.18, 0, 0.172), (0.13, 0.13, 0.078)),  # shoulders
        ellipsoid((-0.16, 0, 0.17), (0.12, 0.105, 0.072)),  # hips
        ellipsoid((0.02, 0, 0.125), (0.2, 0.125, 0.052)),  # sagging belly
        ellipsoid((0.31, 0, 0.185), (0.1, 0.11, 0.06)),  # neck
        ellipsoid((0.44, 0, 0.205), (0.15, 0.128, 0.046)),  # flat skull
        ellipsoid((0.55, 0, 0.193), (0.085, 0.112, 0.033)),  # shovel snout
    ]
    for x, z, w, h in ((-0.3, 0.175, 0.07, 0.066), (-0.38, 0.168, 0.056, 0.06), (-0.46, 0.16, 0.045, 0.054), (-0.54, 0.152, 0.036, 0.048),
                       (-0.62, 0.145, 0.028, 0.041), (-0.7, 0.137, 0.021, 0.033), (-0.77, 0.13, 0.016, 0.025), (-0.83, 0.124, 0.012, 0.017)):
        body.append(ellipsoid((x, 0, z), (0.075, w, h)))  # a deep, narrow swimming tail
    return both(side) + body


def lurker_toes(leg):
    return (-28, 6, 40, 74) if leg[0] == "F" else (-20, 12, 44, 76, 108)


def lurker_toe(foot, angle):
    """The tip of a left foot's toe, ``angle`` degrees outward from straight ahead."""
    a = math.radians(angle)
    return foot + V((0.068 * math.cos(a), 0.068 * math.sin(a), 0.009))


def lurker_jaw():
    return [ellipsoid((0.46, 0, 0.149), (0.14, 0.12, 0.025)), ellipsoid((0.552, 0, 0.152), (0.08, 0.1, 0.02)),
            ellipsoid((0.38, 0, 0.141), (0.09, 0.105, 0.035))]


def lurker_detail(legs, seed, jaw=False):
    """A swamp salamander's hide: warts and ribs in the relief; olive with the light baked in, then the banded tail and
    legs, the inked orange belly, the webbed feet, the lips and the teeth."""
    def detail(obj):
        co = coords(obj)
        f1, _ = cells(co, 34.0, seed)
        g1, _ = cells(co, 15.0, seed + 1)
        up = normals(obj)[:, 2]
        back = smoothstep(-0.15, 0.4, up)
        if jaw:  # inside the lip only, so the shut mouth keeps a skin-coloured rim
            inside = np.hypot((co[:, 0] - 0.46) / 0.155, co[:, 1] / 0.1)
            mouth = smoothstep(0.97, 0.85, inside) * smoothstep(0.35, 0.4, co[:, 0]) * smoothstep(0.55, 0.8, up)
        else:
            mouth = smoothstep(0.36, 0.4, co[:, 0]) * smoothstep(-0.6, -0.85, up)
        toes = smoothstep(0.045, 0.09, co[:, 2])
        small, large = smoothstep(0.36, 0.14, f1), smoothstep(0.3, 0.1, g1)
        ribs = (np.sin(co[:, 0] * 92) * 0.5 + 0.5) ** 3 * smoothstep(0.25, 0.7, 1 - np.abs(up)) * smoothstep(0.24, 0.16, np.abs(co[:, 0]))
        displace(obj, (0.0032 * small + 0.007 * large * back) * (0.25 + 0.75 * back) * toes * (1 - mouth)
                 + 0.006 * fractal(co, 9.0, 3, seed + 2) * toes - 0.004 * ribs)
        co, up = coords(obj), normals(obj)[:, 2]
        cav = curvature(obj) / 0.004
        openness = occlusion(obj, 0.12, 16)
        dark, belly = srgb("#20261a"), srgb("#c0713a")
        mottle = fractal(co, 7.0, 4, seed + 3)
        albedo = mix(srgb("#5f6a3a"), srgb("#7d7646"), smoothstep(0.0, 0.45, fractal(co, 3.5, 2, seed + 4))) * baked_light(obj, openness, 0.5, 0.25)
        albedo = mix(albedo, dark, 0.8 * smoothstep(0.02, 0.2, mottle) * smoothstep(-0.5, 0.1, up))
        # dark bands across the tail and the legs, as a salamander's
        tail = smoothstep(-0.26, -0.32, co[:, 0])
        albedo = mix(albedo, dark, 0.7 * smoothstep(0.1, 0.6, np.sin(co[:, 0] * 58)) * tail)
        limbs = smoothstep(0.14, 0.19, np.abs(co[:, 1])) * smoothstep(0.3, 0.26, co[:, 0])
        albedo = mix(albedo, dark, 0.65 * smoothstep(0.1, 0.7, np.sin(np.abs(co[:, 1]) * 90 + co[:, 2] * 60)) * limbs)
        albedo = mix(albedo, srgb("#a8a368"), 0.65 * large * back + 0.35 * small * back)  # pale-topped warts
        under = smoothstep(-0.15, -0.65, up) * smoothstep(0.04, 0.08, co[:, 2])
        albedo = mix(albedo, mix(belly, srgb("#cfa068"), smoothstep(-0.2, 0.3, mottle)), 0.95 * under)
        albedo = mix(albedo, dark, 0.8 * under * smoothstep(0.1, 0.2, fractal(co, 16.0, 2, seed + 5)))  # inked spots on the belly
        flank = smoothstep(0.35, 0.05, np.abs(up)) * smoothstep(0.1, 0.16, co[:, 2]) * (1 - limbs)
        albedo = mix(albedo, belly, 0.4 * flank * smoothstep(-0.1, 0.3, fractal(co, 11.0, 2, seed + 6)))
        albedo = mix(albedo, srgb("#4d6338"), 0.45 * smoothstep(0.12, 0.4, fractal(co, 5.0, 3, seed + 7)) * smoothstep(0.5, 0.9, up))  # algae
        for leg, (_, _, _, foot) in () if jaw else legs.items():
            mirror = np.array([1, 1 if leg[1] == "L" else -1, 1])
            left, at = co * mirror, np.array(foot) * mirror
            near = smoothstep(0.1, 0.09, np.linalg.norm(left - at, axis=1)) * smoothstep(0.034, 0.022, co[:, 2])
            tips = [np.array(lurker_toe(V(at), angle)) for angle in lurker_toes(leg)]
            toe = np.min([seg_distance(left, at, tip) for tip in tips], axis=0)
            albedo = mix(albedo, srgb("#6b5232"), 0.8 * near * smoothstep(0.007, 0.011, toe) * smoothstep(0.03, 0.045, np.linalg.norm(left - at, axis=1)))  # webbing
            nail = np.min([np.linalg.norm(left - tip, axis=1) for tip in tips], axis=0)
            albedo = mix(albedo, srgb("#14110c"), 0.95 * smoothstep(0.017, 0.012, nail))  # claws
        albedo = mix(albedo, srgb("#6e2b2c"), mouth)
        # needle teeth, a row inside each lip, seen when it gapes
        arc = np.hypot((co[:, 0] - 0.5) / 0.118, co[:, 1] / 0.1)
        row = smoothstep(0.05, 0.02, np.abs(arc - (0.8 if jaw else 0.84))) * smoothstep(0.45, 0.48, co[:, 0])
        albedo = mix(albedo, srgb("#e6dcbc"), 0.95 * row * smoothstep(0.1, 0.35, np.sin(np.arctan2(co[:, 1], co[:, 0] - 0.5) * 24)) * mouth)
        lip = smoothstep(0.012, 0.004, np.abs(co[:, 2] - 0.163)) * smoothstep(0.36, 0.42, co[:, 0])
        albedo = mix(albedo, srgb("#1c2014"), 0.75 * lip * (1 - mouth))
        albedo = albedo * (1 - 0.4 * smoothstep(0.0, 0.6, cav))[:, None] * (1 + 0.25 * smoothstep(0.0, -0.8, cav))[:, None]
        paint(obj, np.maximum(albedo, 0.003), 0.42 + 0.14 * back * (1 - small) - 0.12 * mouth, ao=False, openness=openness)
    return detail


# The game mesh's rings from the snout to the tail's tip: x, z, half height, half width.
LURKER_TRUNK = ((0.622, 0.193, 0.02, 0.05), (0.59, 0.196, 0.03, 0.085), (0.545, 0.2, 0.036, 0.11), (0.49, 0.206, 0.045, 0.125), (0.44, 0.21, 0.052, 0.13),
                (0.385, 0.206, 0.052, 0.125), (0.325, 0.19, 0.06, 0.115), (0.27, 0.178, 0.07, 0.118), (0.225, 0.172, 0.078, 0.128),
                (0.135, 0.168, 0.082, 0.13), (0.06, 0.162, 0.085, 0.13), (-0.03, 0.16, 0.086, 0.13), (-0.115, 0.163, 0.082, 0.122),
                (-0.225, 0.17, 0.074, 0.1), (-0.3, 0.172, 0.068, 0.075), (-0.38, 0.167, 0.06, 0.056), (-0.47, 0.159, 0.054, 0.045),
                (-0.57, 0.149, 0.046, 0.034), (-0.68, 0.139, 0.035, 0.024), (-0.78, 0.129, 0.024, 0.016), (-0.86, 0.121, 0.014, 0.01))
LURKER_AROUND = 12
LURKER_FLANKS = {"F": 8, "H": 12}  # the ring behind which a leg pair grows


def lurker_skin(legs, tree):
    """The trunk, legs and feet as one skin fitted to the sculpt's surface."""
    skin = Skin()
    points = [V((x, 0, z)) for x, z, _, _ in LURKER_TRUNK]
    grid = [skin.ring(ring) for ring in fitted(tree, points, V((0, 0, 1)), [(h, w) for *_, h, w in LURKER_TRUNK], LURKER_AROUND)]
    # each leg takes the place of two quads on the flank
    corners = {leg: [k for k in range(LURKER_AROUND) if (grid[r][k].co + grid[r][(k + 1) % LURKER_AROUND].co).y * (1 if leg[1] == "L" else -1) > 0.2]
               for leg in legs for r in [LURKER_FLANKS[leg[0]]]}
    skin.strip(grid, LURKER_AROUND // 2, {(LURKER_FLANKS[leg[0]], k) for leg, ks in corners.items() for k in ks})
    skin.fan(grid[0], points[0] + V((0.012, 0, 0)))
    skin.fan(grid[-1], points[-1] - V((0.03, 0, 0.004)))
    for leg, (_, attach, knee, foot) in legs.items():
        r, ks = LURKER_FLANKS[leg[0]], corners[leg]
        ks = ks + [(ks[-1] + 1) % LURKER_AROUND]
        rim = [grid[r][k] for k in ks] + [grid[r + 1][k] for k in reversed(ks)]
        side = 1 if leg[1] == "L" else -1
        shin = lambda u: knee.lerp(foot, u)
        path = [attach.lerp(knee, u) for u in (0, 0.42, 0.8)] + [knee, shin(0.24), shin(0.6), shin(0.86)]
        girths = (0.05, 0.043, 0.036, 0.038, 0.036, 0.031, 0.025)
        first = rim[0].co - attach
        rings = fitted(tree, path, first, [(g, g) for g in girths], len(rim))[1:]
        # the rings run round the leg the way the rim does
        turn = (rim[0].co - attach).cross(rim[1].co - attach).dot(knee - attach)
        rows = [rim] + [skin.ring(ring if turn > 0 else ring[:1] + ring[:0:-1]) for ring in rings]
        inner = min(range(len(rim)), key=lambda i: (round(rows[-1][i].co.y * side, 5), i))
        skin.strip(rows, inner)
        # the foot: a webbed paddle, pointed at each toe
        toes = lurker_toes(leg)
        outline = [(toes[0] - 100, 0.026)]
        for a, b in zip(toes, toes[1:] + (None,)):
            outline.append((a, 0.076))
            if b is not None:
                outline.append(((a + b) / 2, 0.05))
        outline.append((toes[-1] + 100, 0.026))
        at = V((foot.x, foot.y * side, 0))
        edge = [at + V((0.004 + d * math.cos(math.radians(a)), 0.004 + d * math.sin(math.radians(a)), 0.006)) for a, d in outline]
        sole = skin.ring([V((p.x, p.y * side, p.z)) for p in edge])
        skin.fan(sole, V((foot.x + 0.008, foot.y, 0.044)))
        skin.fan(sole[::-1], V((foot.x + 0.008, foot.y + 0.006 * side, 0.0)))
        skin.fan(rows[-1], V((foot.x, foot.y, 0.012)))
    return skin.object("lurker_skin")


def fin_strip(name, tree, stations, hint, sink=0.012, thick=0.008):
    """A fin as one low wedge along the back or under the tail: ``stations`` are (x, height), ``hint`` the way it stands."""
    hint = V(hint).normalized()
    skin, rows = Skin(), []
    for x, height in stations:
        hit = tree.ray_cast(V((x, 0, 0.17)) + hint * 0.4, -hint, 0.6)[0]
        root = hit - hint * sink
        rows.append((root, height, [root + V((0, thick, 0)), root + hint * (height + sink), root - V((0, thick, 0))]))
    rings = [skin.ring(points) for *_, points in rows]
    skin.strip(rings, 0, {(r, 2) for r in range(len(rings))})  # open below, inside the body
    return skin.object(name), rows


def fin_detail(rows, ribs, seed):
    """The fin's skin: dark at the root and burnt orange at the edge, with a dark ray up to each point."""
    xs = np.array([root.x for root, *_ in rows])[::-1]
    roots = np.array([root.z for root, *_ in rows])[::-1]
    heights = np.array([height + 0.012 for _, height, _ in rows])[::-1]

    def detail(obj):
        co = coords(obj)
        rise = np.abs(co[:, 2] - np.interp(co[:, 0], xs, roots)) / np.interp(co[:, 0], xs, heights)
        albedo = mix(srgb("#33401f"), srgb("#cf6d2c"), smoothstep(0.35, 0.8, rise + 0.3 * fractal(co, 20.0, 2, seed)))
        rays = smoothstep(0.55, 0.9, np.cos((co[:, 0] - xs[-1]) * ribs) * 0.5 + 0.5)
        paint(obj, mix(albedo, srgb("#1d2415"), 0.65 * rays * smoothstep(1.0, 0.7, rise)), 0.45, ao=False)
    return detail


def gill_detail(root, along, barb, length, seed):
    """A gill plume: red barbs swept up off a dark quill, with dark gaps between them."""
    root, along, barb = (np.array(v) for v in (root, along, barb))

    def detail(obj):
        co = coords(obj)
        u, across = (co - root) @ along / length, (co - root) @ barb
        teeth = np.sin((u * length - 0.7 * np.abs(across)) * 330 + 1.5 * fractal(co, 30.0, 1, seed))
        albedo = mix(srgb("#4a1512"), srgb("#b8432f"), smoothstep(-0.3, 0.4, teeth))
        albedo = mix(albedo, srgb("#6e211a"), smoothstep(0.006, 0.003, np.abs(across)))
        paint(obj, albedo * (0.65 + 0.5 * np.clip(u, 0, 1))[:, None], 0.4, ao=False)
    return detail


def lurker_parts(legs, seed):
    influences = [("Body", (-0.2, 0, 0.17), (0.24, 0, 0.18), 0.09, 0.1), ("Head", (0.34, 0, 0.2), (0.62, 0, 0.19), 0.09, 0.06),
                  ("Tail1", (-0.29, 0, 0.18), (-0.45, 0, 0.17), 0.07, 0.05), ("Tail2", (-0.48, 0, 0.16), (-0.65, 0, 0.145), 0.05, 0.035),
                  ("Tail3", (-0.68, 0, 0.14), (-0.86, 0, 0.12), 0.035, 0.02)]
    trunk = len(influences)
    for leg, (_, attach, knee, foot) in legs.items():
        influences += [(f"Leg{leg}", tuple(attach), tuple(knee), 0.045, 0.034), (f"Shin{leg}", tuple(knee), tuple(foot), 0.034, 0.03)]

    def sculpted(name, elements, voxel):
        obj = metaball_mesh(name, elements, voxel * 1.6)
        remesh(obj, voxel)
        return obj

    def spined(obj, bones):
        weights = segment_weights(coords(obj), influences[:bones])
        bind(obj, [(name, weights[:, i]) for i, (name, *_) in enumerate(influences[:bones])])

    high = sculpted("lurker_sculpt", lurker_sculpt(legs), 0.0055)
    tree = surface(high)
    low = lurker_skin(legs, tree)
    spined(low, len(influences))
    lurker_detail(legs, seed)(high)
    parts = [baked_part("lurker_body", high, low, "warty")]

    high = sculpted("lurker_jaw_sculpt", lurker_jaw(), 0.005)
    chin = Skin()
    points = [V((x, 0, z)) for x, z in ((0.615, 0.152), (0.575, 0.151), (0.51, 0.15), (0.43, 0.147), (0.35, 0.144))]
    rings = [chin.ring(ring) for ring in fitted(surface(high), points, V((0, 0, 1)), ((0.014, 0.05), (0.02, 0.085), (0.024, 0.11), (0.026, 0.118), (0.032, 0.1)), 8)]
    chin.strip(rings, 4)
    chin.fan(rings[0], points[0] + V((0.012, 0, 0)))
    chin.fan(rings[-1], points[-1] - V((0.04, 0, 0)))
    low = chin.object("lurker_jaw")
    # The jaw hangs from its hinge and blends into the throat there, so the cheeks stretch as it gapes.
    hinge = smoothstep(0.32, 0.4, coords(low)[:, 0])
    bind(low, [("Jaw", hinge), ("Head", 1 - hinge)])
    lurker_detail(legs, seed + 10, jaw=True)(high)
    parts.append(baked_part("lurker_jaw", high, low, "skin"))

    for s, tag in ((1, "L"), (-1, "R")):
        eye = lambda *grid: sphere(f"lurker_eye_{tag}", (0.433, s * 0.1, 0.252), 0.0265, *grid)
        look = eye_detail((0.55, s * 0.75, 0.35), "#f0b429", "#080604", slit=True, sclera="#5a3a12")
        low = eye(7, 4)
        bind(low, "Head")
        parts.append(baked_part(low.name, dense(eye(12, 8), 2, look), low, "smooth"))
        # three gill plumes a side, each a flat leaf
        for i, (rise, back, length) in enumerate(((40, 30, 0.125), (20, 38, 0.135), (-3, 46, 0.115))):
            el, az = math.radians(rise), math.radians(90 + back)
            d = V((math.cos(el) * math.cos(az), s * math.cos(el) * math.sin(az), math.sin(el)))
            root = V((0.3 - 0.012 * i, s * (0.108 + 0.012 * i), 0.215 - 0.022 * i))
            barb = d.cross(V((1, 0, 0.35))).normalized()
            thick = d.cross(barb)
            droop = lambda u: root + d * (length * u) + V((-0.045 * u * u, 0, -0.03 * u * u))
            gill = Skin()
            rings = [gill.ring([droop(u) + barb * w, droop(u) + thick * t, droop(u) - barb * w, droop(u) - thick * t])
                     for u, w, t in ((0, 0.014, 0.008), (0.45, 0.033, 0.007))] + [gill.ring([droop(1.08)])]
            gill.strip(rings, 1)
            low = gill.object(f"lurker_gill_{tag}{i}")
            bind(low, "Head")
            source = dense(duplicate(low, f"{low.name}_high"), 3, gill_detail(root, d, barb, length, seed + 20 + i))
            parts.append(baked_part(low.name, source, low, "smooth"))
    # the crest from the nape over the back, drawn out into the tail's fin, and the fin under the tail
    pitch, n = 0.05, 23
    over = [(0.265 - pitch * i, (0.014 + 0.032 * math.sin(math.pi * min(1.0, (i + 0.6) / 10.5)) ** 0.8 if i < 9 else
                                 0.02 + 0.045 * math.sin(math.pi * (i - 8.4) / 15) ** 0.7) * (0.68 if i % 2 else 1.0)) for i in range(n)]
    under = [(-0.29 - 0.055 * i, 0.04 * math.sin(math.pi * (0.12 + 0.76 * i / 10)) ** 0.6 * (0.75 if i % 2 else 1.0)) for i in range(11)]
    for tag, stations, hint, ribs in (("crest", over, (-0.25, 0, 1), math.pi / pitch), ("keel", under, (-0.25, 0, -1), math.pi / 0.055)):
        low, rows = fin_strip(f"lurker_{tag}", tree, stations, hint)
        spined(low, trunk)
        parts.append(baked_part(low.name, dense(duplicate(low, f"{low.name}_high"), 3, fin_detail(rows, ribs, seed + 4)), low, "fin"))
    return parts


# ---------------------------------------------------------------- spider

SPIDER_FIT = 20.2  # metres per source unit: the Quaternius body at the rig's length
SPIDER_LEG_PAIRS = {"FrontLeg": 1, "MidFrontLeg": 2, "MidBackLeg": 3, "BackLeg": 4}


def spider_source(source_path):
    """The CC0 Quaternius spider's mesh as islands in rig axes, and its leg joints: (islands [(co, faces, group sums)],
    {leg: [hip, knee, ankle, foot]})."""
    before, actions = set(bpy.data.objects), set(bpy.data.actions)
    bpy.ops.import_scene.gltf(filepath=source_path)
    loaded = [o for o in bpy.data.objects if o not in before]
    armature = next(o for o in loaded if o.type == "ARMATURE")
    mesh = next(o for o in loaded if o.type == "MESH" and o.find_armature() == armature)
    fit = lambda p: V((-p[2] * SPIDER_FIT + 0.04, p[0] * SPIDER_FIT, -p[1] * SPIDER_FIT + 0.055))
    heads = {b.name: fit(b.head_local) for b in armature.data.bones}
    joints = {}
    for name, pair in SPIDER_LEG_PAIRS.items():
        for side in "LR":
            foot = "FrontFoot2.R" if (name, side) == ("FrontLeg", "R") else f"{name[:-3]}Foot.{side}"
            joints[f"{side}{pair}"] = [heads[f"{name}.{side}"], heads[f"{name}2.{side}"], heads[f"{name}3.{side}"], heads[foot]]
    names = {g.index: g.name for g in mesh.vertex_groups}
    bm = bmesh.new()
    bm.from_mesh(mesh.data)
    deform = bm.verts.layers.deform.active
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-7)  # the glTF's split normals
    bm.verts.index_update()
    islands, seen = [], set()
    for start in bm.verts:
        if start in seen:
            continue
        stack, found = [start], []
        seen.add(start)
        while stack:
            v = stack.pop()
            found.append(v)
            for edge in v.link_edges:
                other = edge.other_vert(v)
                if other not in seen:
                    seen.add(other)
                    stack.append(other)
        found.sort(key=lambda v: v.index)
        index = {v: i for i, v in enumerate(found)}
        totals = {}
        for v in found:
            for g, w in v[deform].items():
                totals[names[g]] = totals.get(names[g], 0.0) + w
        faces = sorted({f for v in found for f in v.link_faces}, key=lambda f: f.index)
        islands.append(([fit(v.co) for v in found], [[index[v] for v in f.verts] for f in faces], totals))
    bm.free()
    for obj in loaded:
        bpy.data.objects.remove(obj, do_unlink=True)
    for action in [a for a in bpy.data.actions if a not in actions]:
        bpy.data.actions.remove(action)
    return islands, joints


def island_mesh(name, co, faces, quads=True):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata([tuple(p) for p in co], [], faces)
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    if quads:
        bm = bmesh.new()
        bm.from_mesh(mesh)
        bmesh.ops.join_triangles(bm, faces=bm.faces[:], angle_face_threshold=math.radians(50), angle_shape_threshold=math.radians(60))
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
        bm.to_mesh(mesh)
        bm.free()
    return obj


def relay(co, old, new, thicken):
    """Carry points wrapped round the polyline ``old`` onto the polyline ``new``: each span turned, stretched to the new
    length and ``thicken``ed (per span), the spans blended round the joints."""
    co = np.array([tuple(p) for p in co])
    total, weight = np.zeros_like(co), np.zeros(len(co))
    for a, b, c, d, fat in zip(old, old[1:], new, new[1:], thicken):
        turn = (b - a).rotation_difference(d - c).to_matrix()
        t = ((co - np.array(a)) @ np.array(b - a)) / (b - a).length_squared
        off = co - np.array(a) - np.outer(t, np.array(b - a))
        placed = np.array(c) + np.outer(t, np.array(d - c)) + (off @ np.array(turn).T) * fat
        w = (seg_distance(co, a, b) + 0.004) ** -6
        total += placed * w[:, None]
        weight += w
    return total / weight[:, None]


def strokes(co, along, width, length, seed):
    """Noise in about -0.5..0.5 drawn out ``along`` one direction: bristles ``width`` metres across and ``length`` long."""
    a = np.array(V(along).normalized())
    side = np.array(V(along).orthogonal().normalized())
    return fractal(co @ np.stack([a / length, side / width, np.cross(a, side) / width], 1), 1.0, 2, seed)


def bristle_detail(seed, colour, lie, depth=0.004, rough=0.68):
    """Chitin under a coat of bristles, all in the paint and the relief: ``colour(co, nr)`` is the ground they grow on
    (linear RGB), ``lie(co)`` the directions they lie in, as [(share per point, direction), ...]."""
    def detail(obj):
        co, nr = coords(obj), normals(obj)
        lies = lie(co)
        coarse = sum(share * strokes(co, d, 0.0085, 0.05, seed + i) for i, (share, d) in enumerate(lies))
        fine = sum(share * strokes(co, d, 0.0045, 0.03, seed + 5 + i) for i, (share, d) in enumerate(lies))
        lumps = fractal(co, 26.0, 2, seed + 11)
        openness = occlusion(obj, 0.12, 12)
        albedo = colour(co, nr) * baked_light(obj, openness, 0.45, 0.3)
        displace(obj, depth * (0.9 * coarse + 0.5 * fine + 0.4 * lumps))
        albedo = albedo * np.clip(1 + 0.95 * coarse + 0.55 * fine + 0.4 * lumps, 0.3, 1.8)[:, None]
        albedo = mix(albedo, srgb(SPIDER_COAT["hair"]), 0.38 * smoothstep(0.16, 0.36, coarse + 0.5 * fine))  # the longest, pale ones
        paint(obj, np.maximum(albedo, 0.003), rough - 0.1 * smoothstep(0.1, -0.2, coarse), ao=False, openness=openness)
    return detail


SPIDER_COAT = {"ground": "#4f3b29", "dark": "#1e1611", "band": "#a07e50", "mark": "#cfab70", "hair": "#a08a66"}


def spider_body_colour(seed):
    ground, dark, band, mark = (srgb(SPIDER_COAT[k]) for k in ("ground", "dark", "band", "mark"))

    def colour(co, nr):
        x, y, up = co[:, 0], np.abs(co[:, 1]), nr[:, 2]
        albedo = mix(ground, dark, smoothstep(-0.1, 0.3, fractal(co, 9.0, 3, seed)))
        abdomen = smoothstep(-0.07, -0.12, x)
        # the folium: a pale leaf down the abdomen's back, notched by dark chevrons
        along = np.clip((-0.12 - x) / 0.34, 0, 1)
        half = 0.062 * np.sin(np.pi * np.clip(0.12 + 0.8 * along, 0, 1)) + 0.012 * np.abs(np.sin(along * 16))
        leaf = smoothstep(half, half - 0.02, y) * smoothstep(0.15, 0.45, up) * abdomen
        albedo = mix(albedo, mark, 0.9 * leaf)
        chevrons = smoothstep(0.25, 0.65, np.sin((x - 0.9 * y) * 85)) * smoothstep(0.14, 0.02, y)
        albedo = mix(albedo, dark, 0.92 * chevrons * leaf)
        rim = smoothstep(0.02, 0.008, np.abs(y - half - 0.006)) * smoothstep(0.1, 0.4, up) * abdomen
        albedo = mix(albedo, dark, 0.8 * rim)
        flecks = smoothstep(0.2, 0.42, fractal(co, 26.0, 2, seed + 3)) * abdomen * (1 - leaf)
        albedo = mix(albedo, band, 0.55 * flecks)
        # the head shield: pale margins and a dark mask that rays out from its groove
        shield = 1 - abdomen
        rays = np.sin(np.arctan2(co[:, 1], x - 0.03) * 8) * 0.5 + 0.5
        albedo = mix(albedo, band, 0.6 * shield * smoothstep(0.35, 0.75, up) * smoothstep(0.35, 0.8, rays))
        albedo = mix(albedo, dark, 0.7 * shield * smoothstep(0.035, 0.012, np.hypot(x - 0.03, y)))
        return mix(albedo, dark, 0.7 * smoothstep(0.1, -0.5, up))
    return colour


def sliced(co, xs, reach):
    """Where a shape along X lies at each of ``xs``: its middle, half height and half width there."""
    out = []
    for x in xs:
        near = co[np.abs(co[:, 0] - x) < reach]
        low, high = near.min(0), near.max(0)
        out.append((V((x, *((low + high) / 2)[1:])), (high[2] - low[2]) / 2, (high[1] - low[1]) / 2))
    return out


def fitted_along(name, high, xs, reach, around):
    """A closed game mesh of rings across X at ``xs``, fitted to the source ``high``; its ends close at the outer ``xs``."""
    cuts = sliced(cloud(high), xs[1:-1], reach)
    skin = Skin()
    rings = [skin.ring(ring) for ring in fitted(surface(high), [p for p, *_ in cuts], V((0, 0, 1)), [(h, w) for _, h, w in cuts], around)]
    skin.strip(rings, around // 2)
    skin.fan(rings[0], V((xs[0], *cuts[0][0][1:])))
    skin.fan(rings[-1], V((xs[-1], *cuts[-1][0][1:])))
    return skin.object(name)


SPIDER_BODY = (0.2, 0.185, 0.15, 0.1, 0.045, -0.01, -0.055, -0.085, -0.115, -0.15, -0.2, -0.26, -0.32, -0.38, -0.425, -0.455, -0.471, -0.478)


def spider_parts(legs, source_path, seed):
    islands, joints = spider_source(source_path)
    ground, dark, band = (srgb(SPIDER_COAT[k]) for k in ("ground", "dark", "band"))
    parts, eyes = [], []
    red = lambda s: eye_detail((0.8, s * 0.35, 0.45), "#b3241a", "#2b0504", sclera="#470b08")
    for co, faces, totals in islands:
        groups = {g.rsplit(".", 1)[0].rstrip("23") + g[-2:] for g in totals if "Leg" in g}
        owner = max(totals, key=totals.get)
        if "Abdomen" in totals:  # the body
            body = island_mesh("spider_body_source", co, faces)
            apply_modifier(body, "SUBSURF", levels=1, render_levels=1)
            c = coords(body)
            # a heavier, egg-shaped abdomen lifted behind a narrow waist, and a flatter head shield
            rear = smoothstep(-0.08, -0.2, c[:, 0])
            c[:, 2] += 0.022 * rear
            c[:, 1] *= 1 - 0.12 * (1 - rear)
            body.data.vertices.foreach_set("co", c.reshape(-1))
            body.data.update()
        elif groups:  # a leg, laid along the rig's leg with a slight bow in its shin
            leg = f"{owner[-1]}{SPIDER_LEG_PAIRS[owner.rsplit('.', 1)[0].rstrip('23').replace('Foot', 'Leg')]}"
            d, attach, knee, foot = legs[leg]
            old = joints[leg]
            share = (old[2] - old[1]).length / ((old[2] - old[1]).length + (old[3] - old[2]).length)
            bow = knee.lerp(foot, share) + d * 0.016 + V((0, 0, 0.012))
            root = attach - V((0, 0.02 if attach.y > 0 else -0.02, 0))
            placed = relay(co, old, [root, knee, bow, foot], (1.75, 1.55, 1.3))
            placed[:, 2] = np.maximum(placed[:, 2], 0.0)
            high = island_mesh(f"spider_leg_{leg}_source", placed, faces)
            apply_modifier(high, "SUBSURF", levels=1, render_levels=1)
            # the game leg: rings along the rig's leg, closest round the knee
            path = [root.lerp(knee, 0.12), root.lerp(knee, 0.5), root.lerp(knee, 0.86), knee, knee.lerp(bow, 0.3), bow, bow.lerp(foot, 0.35), bow.lerp(foot, 0.7)]
            at = cloud(high)
            path = [middle(at, p, t, 0.008, 0.05) for p, t in zip(path, tangents(path))]
            skin = Skin()
            rings = [skin.ring(ring) for ring in fitted(surface(high), path, V((0, 0, 1)), [(0.03, 0.03)] * 6 + [(0.016, 0.016), (0.01, 0.01)], 6)]
            rings.append(skin.ring([foot]))
            skin.strip(rings, 3)
            skin.fan(rings[0], V((attach.x - 0.03 * d.x, 0.2 * attach.y, attach.z)))  # deep in the body, so no swing bares it
            low = skin.object(f"spider_leg_{leg}")
            c = coords(low)
            shin = smoothstep(-0.02, 0.02, seg_distance(c, attach, knee) - seg_distance(c, knee, foot))
            bind(low, [(f"Shin{leg}", shin), (f"Leg{leg}", 1 - shin)])
            run = [np.array(attach), np.array(knee), np.array(foot)]
            upper, lower = np.linalg.norm(run[1] - run[0]), np.linalg.norm(run[2] - run[1])
            on_shin = lambda co, run=run: seg_distance(co, run[1], run[2]) < seg_distance(co, run[0], run[1])

            def colour(co, nr, run=run, upper=upper, lower=lower, on_shin=on_shin):
                s = np.where(on_shin(co), upper + along_axis(run[1], run[2])(co) * lower, along_axis(run[0], run[1])(co) * upper) / (upper + lower)
                albedo = mix(ground, dark, smoothstep(-0.2, 0.3, fractal(co, 14.0, 2, seed + 5)))
                for at, width in ((0.18, 0.035), (0.36, 0.035), (0.56, 0.05), (0.75, 0.04)):
                    albedo = mix(albedo, band, 0.95 * smoothstep(width, width * 0.55, np.abs(s - at)))
                    albedo = mix(albedo, dark, 0.8 * smoothstep(0.022, 0.01, np.abs(s - at - width - 0.012)))
                return mix(albedo, dark, 0.9 * smoothstep(0.86, 0.96, s))
            lie = lambda co, on_shin=on_shin, thigh=knee - attach, calf=foot - knee: [(on_shin(co).astype(float), calf), (1.0 - on_shin(co), thigh)]
            parts.append(baked_part(low.name, dense(high, 3, bristle_detail(seed + 10, colour, lie, 0.0035)), low, "smooth"))
        elif len(co) > 90:  # an eye
            centre = sum(co, Vector()) / len(co)
            eyes.append((centre, max((p - centre).length for p in co) * 0.82))
        else:  # a feeler beside the fangs, drawn back toward the head
            root = max(co, key=lambda p: -p.x)
            high = island_mesh(f"spider_palp_{'L' if root.y > 0 else 'R'}_source", [root + (p - root) * 0.72 for p in co], faces)
            x0, x1 = coords(high)[:, 0].min(), coords(high)[:, 0].max()
            low = fitted_along(high.name[:-7], high, [x0 + (x1 - x0) * u for u in (0, 0.2, 0.5, 0.8, 1)], 0.008, 5)
            bind(low, "Body")
            parts.append(baked_part(low.name, dense(high, 2, bristle_detail(
                seed + 20, lambda co, nr: mix(ground, band, smoothstep(0.2, 0.3, co[:, 0])), lambda co: [(1.0, V((1, 0, -0.3)))], 0.003)), low, "smooth"))
    low = fitted_along("spider_body", body, SPIDER_BODY, 0.008, 12)
    abdomen = smoothstep(-0.05, -0.11, coords(low)[:, 0])
    bind(low, [("Abdomen", abdomen), ("Body", 1 - abdomen)])
    dense(body, 3, bristle_detail(seed, spider_body_colour(seed + 4), lambda co: [(1.0, V((-1, 0, 0.05)))], 0.006))
    # the four eyes stand on the source; the two small ones, under 4 cm, stay in the maps
    small = [dense(sphere(f"spider_eye_{i}_source", centre - V((0.004, 0, 0)), radius, 10, 6), 2, red(1 if centre.y > 0 else -1))
             for i, (centre, radius) in enumerate(eyes) if radius < 0.02]
    parts.append(baked_part("spider_body", join([body, *small], "spider_body_source"), low, "smooth"))
    for i, (centre, radius) in enumerate(eyes):
        if radius >= 0.02:
            eye = lambda *grid: sphere(f"spider_eye_{i}", centre - V((0.004, 0, 0)), radius, *grid)
            low = eye(6, 4)
            bind(low, "Body")
            parts.append(baked_part(low.name, dense(eye(10, 6), 2, red(1 if centre.y > 0 else -1)), low, "smooth"))
    # the fangs: a bristled base on each fang bone and a long curved point, both swinging with it
    for s, bone in ((1, "FangL"), (-1, "FangR")):
        base = lambda *grid: sphere(f"spider_chelicera_{bone[-1]}", (0.175, s * 0.034, 0.158), 0.034, *grid, (0.85, 0.78, 1.25))
        low = base(6, 4)
        bind(low, bone)
        parts.append(baked_part(low.name, dense(base(10, 7), 3, bristle_detail(
            seed + 30, lambda co, nr: np.tile(dark * 1.6, (len(co), 1)), lambda co: [(1.0, V((0.2, 0, -1)))], 0.003)), low, "smooth"))
        point = lambda segments: solid(f"spider_fang_{bone[-1]}", lambda bm: tube(
            bm, [(0.19, s * 0.036, 0.13), (0.206, s * 0.037, 0.105), (0.207, s * 0.032, 0.08), (0.194, s * 0.024, 0.056)], [0.0135, 0.0115, 0.0075, 0.0008], segments))
        low = point(4)
        bind(low, bone)
        parts.append(baked_part(low.name, dense(point(8), 1, solid_colour(("#3a1710", "#120604"), 0.22, seed=seed + 7)), low, "bone"))
    return parts


# ---------------------------------------------------------------- river crayfish

CRAYFISH_COLOURS = {"shell": "#5a4526", "dark": "#241c12", "edge": "#a88a55", "claw": "#7c3a20", "tip": "#d98a4a", "under": "#b99a68"}


def shell_detail(seed, base="shell", rough=0.38, spots=0.0018, edge=None, under=lambda co: 1.0):
    """Armour: pitted and knobbed, mottled dark over ``base``, worn pale along its rims (``edge(co)`` 0..1, dark where it is
    negative) and pale underneath as far as ``under(co)`` allows."""
    colours = {k: srgb(v) for k, v in CRAYFISH_COLOURS.items()}

    def detail(obj):
        co = coords(obj)
        f1, _ = cells(co, 62.0, seed)
        knobs = smoothstep(0.34, 0.12, f1)
        up = normals(obj)[:, 2]
        displace(obj, spots * knobs * smoothstep(-0.4, 0.2, up) + 0.0016 * fractal(co, 24.0, 3, seed + 1))
        co, up = coords(obj), normals(obj)[:, 2]
        albedo = mix(colours[base], colours["dark"], 0.8 * smoothstep(0.0, 0.32, fractal(co, 11.0, 4, seed + 2)) * smoothstep(-0.5, 0.2, up))
        albedo = mix(albedo, colours["edge"], 0.45 * smoothstep(0.12, 0.4, fractal(co, 30.0, 2, seed + 3)) + 0.35 * knobs)
        if edge is not None:
            rim = edge(co)
            albedo = mix(albedo, colours["edge"], 0.85 * np.clip(rim, 0, 1))
            albedo = mix(albedo, colours["dark"], 0.9 * np.clip(-rim, 0, 1))
        albedo = mix(albedo, colours["under"], 0.8 * under(co) * smoothstep(-0.25, -0.7, up))
        paint(obj, albedo, rough + 0.12 * knobs)
    return detail


def crayfish_parts(legs, hands, seed):
    """``hands``: side -> (side sign, size, the hand's rest height, palm radii, where the fingers start and end (x)).

    Every plate and limb is one builder run twice, ``build(bm, pick)`` with ``pick(fine, coarse)``: finely for the bake
    source and coarsely for the game mesh. Its spines and most of its teeth, under 5 cm, are only on the source."""
    parts = []

    def add(name, build, detail, weights, kind="bone", subdivisions=2):
        fine = solid(f"{name}_source", lambda bm: build(bm, lambda fine, coarse: fine))
        low = solid(name, lambda bm: build(bm, lambda fine, coarse: coarse))
        bind(low, weights)
        parts.append(baked_part(name, dense(fine, subdivisions, detail), low, kind))

    # The carapace: one long saddle, pinched by the cervical groove, drawn out into the rostrum.
    profile = ((-0.125, 0.15, 0.078, 0.052, 0.04), (-0.115, 0.151, 0.09, 0.066, 0.05), (-0.07, 0.153, 0.101, 0.079, 0.058), (0.0, 0.155, 0.108, 0.088, 0.062),
               (0.06, 0.156, 0.107, 0.088, 0.062), (0.1, 0.157, 0.102, 0.083, 0.06), (0.113, 0.157, 0.096, 0.076, 0.058), (0.13, 0.158, 0.099, 0.08, 0.057),
               (0.175, 0.161, 0.085, 0.066, 0.05), (0.21, 0.166, 0.062, 0.05, 0.04), (0.235, 0.172, 0.04, 0.034, 0.028), (0.262, 0.178, 0.021, 0.02, 0.016),
               (0.3, 0.184, 0.012, 0.011, 0.01), (0.345, 0.196, 0.0016, 0.0016, 0.0016))

    def carapace(bm, pick):
        kept = pick(profile, [profile[i] for i in (0, 1, 2, 3, 5, 7, 8, 9, 10, 11, 13)])
        loft(bm, [(x, 0, z) for x, z, *_ in kept], [(w, a, b, 2.3) for _, _, w, a, b in kept], pick(20, 12))
        for s in pick((1, -1), ()):
            spike(bm, (0.262, s * 0.017, 0.184), (0.297, s * 0.026, 0.198), 0.006)  # beside the rostrum's tip
            spike(bm, (0.2, s * 0.05, 0.2), (0.236, s * 0.056, 0.215), 0.009)  # behind each eye
            spike(bm, (0.13, s * 0.09, 0.185), (0.158, s * 0.108, 0.19), 0.008)
            spike(bm, (0.125, s * 0.095, 0.16), (0.15, s * 0.116, 0.16), 0.008)

    def groove(co):
        # the cervical groove sweeps forward down each cheek; the midline seam runs behind it
        sweep = co[:, 0] - 0.113 - 0.9 * np.maximum(0.0, 0.2 - co[:, 2]) ** 1.2
        lines = smoothstep(0.011, 0.004, np.abs(sweep)) * smoothstep(0.1, 0.13, co[:, 2])
        seam = smoothstep(0.007, 0.002, np.abs(np.abs(co[:, 1]) - 0.012)) * smoothstep(0.1, 0.08, co[:, 0]) * smoothstep(0.2, 0.22, co[:, 2])
        rear = smoothstep(-0.105, -0.113, co[:, 0])
        ridge = smoothstep(0.2, 0.24, co[:, 0]) * smoothstep(0.55, 0.8, np.abs(co[:, 1]) / np.interp(co[:, 0], [0.2, 0.262, 0.345], [0.066, 0.02, 0.003]))
        return rear + ridge - lines - 0.7 * seam
    add("crayfish_carapace", carapace, shell_detail(seed, edge=groove, spots=0.0026, under=lambda co: smoothstep(0.23, 0.16, co[:, 0])), "Body", subdivisions=3)

    # The tail: two overlapping plates to each of its three bones, each with a pointed side flap, then the fan.
    plates = (("Tail1", -0.115, 0.15, 0.092, 0.07), ("Tail1", -0.17, 0.149, 0.09, 0.068), ("Tail2", -0.225, 0.143, 0.085, 0.064), ("Tail2", -0.277, 0.135, 0.079, 0.059),
              ("Tail3", -0.327, 0.126, 0.072, 0.053), ("Tail3", -0.373, 0.117, 0.064, 0.046))
    for i, (bone, x, z, w, h) in enumerate(plates):
        def plate(bm, pick, x=x, z=z, w=w, h=h):
            kept = pick((0, 1, 2, 3, 4), (0, 2, 3))
            loft(bm, [((x + 0.012, 0, z), (x, 0, z), (x - 0.04, 0, z - 0.004), (x - 0.06, 0, z - 0.007), (x - 0.064, 0, z - 0.008))[k] for k in kept],
                 [((w * 0.8, h * 0.78, 0.03, 2.4), (w * 0.94, h * 0.93, 0.036, 2.4), (w, h, 0.036, 2.4), (w * 1.02, h * 1.03, 0.034, 2.4), (w * 0.9, h * 0.9, 0.028, 2.4))[k] for k in kept],
                 pick(18, 10))
            for s in (1, -1):
                tube(bm, [(x - 0.022, s * w * 0.9, z - 0.012), (x - 0.034, s * w * 0.99, z - 0.036), (x - 0.05, s * w * 0.95, z - 0.062)],
                     [0.02, 0.019, 0.0015], pick(6, 4), ovals=[(0.022, 0.012), (0.019, 0.009), (0.0015, 0.0015)])
        rim = lambda co, x=x: smoothstep(x - 0.05, x - 0.057, co[:, 0]) - smoothstep(x - 0.034, x - 0.042, co[:, 0]) * smoothstep(x - 0.056, x - 0.05, co[:, 0]) - 0.8 * smoothstep(x - 0.004, x + 0.006, co[:, 0])
        add(f"crayfish_plate_{i}", plate, shell_detail(seed + 2 + i, edge=rim, spots=0.0014), bone)

    def fan(bm, pick):
        def leaf(root, tip, width, thick=0.007):
            root, tip = V(root), V(tip)
            kept = pick((0, 1, 2, 3, 4), (0, 2, 3, 4))
            loft(bm, [root.lerp(tip, (0, 0.25, 0.6, 0.88, 1.0)[k]) for k in kept],
                 [(width * a, thick * b, thick * b, 2.2) for a, b in (((0.45, 1.2), (0.8, 1.2), (1.0, 0.9), (0.85, 0.6), (0.4, 0.3))[k] for k in kept)], pick(10, 4))
        leaf((-0.415, 0, 0.108), (-0.53, 0, 0.086), 0.034, 0.009)
        for s in (1, -1):
            leaf((-0.42, s * 0.03, 0.104), (-0.522, s * 0.076, 0.086), 0.03)
            leaf((-0.418, s * 0.042, 0.1), (-0.498, s * 0.122, 0.084), 0.031)
    fringe = lambda co: smoothstep(-0.5, -0.525, co[:, 0] - 0.22 * np.abs(co[:, 1])) - 0.8 * smoothstep(0.35, 0.8, np.sin(np.arctan2(co[:, 1], -0.36 - co[:, 0]) * 34)) * smoothstep(-0.44, -0.47, co[:, 0])
    add("crayfish_fan", fan, shell_detail(seed + 9, edge=fringe, spots=0.0008, under=lambda co: 0.0), "Fan")

    # Mouthparts, feelers, eyes.
    def mouth(bm, pick):
        for s in (1, -1):
            tube(bm, [(0.14, s * 0.03, 0.102), (0.2, s * 0.032, 0.1), (0.24, s * 0.03, 0.108), (0.252, s * 0.02, 0.13), (0.246, s * 0.013, 0.147)], [0.017, 0.019, 0.016, 0.011, 0.004], pick(7, 4))
            loft(bm, [(0.205, s * 0.052, 0.165), (0.25, s * 0.062, 0.166), (0.288, s * 0.058, 0.17)], [(0.014, 0.004, 0.004, 2), (0.015, 0.004, 0.004, 2), (0.002, 0.002, 0.002, 2)], pick(8, 4))
            tube(bm, [(0.235, s * 0.02, 0.17), (0.28, s * 0.032, 0.178), (0.335, s * 0.055, 0.2), (0.375, s * 0.075, 0.214)], [0.007, 0.005, 0.0032, 0.0008], pick(5, 3))
    add("crayfish_mouth", mouth, solid_colour((CRAYFISH_COLOURS["under"], CRAYFISH_COLOURS["claw"]), 0.45, seed=seed + 12), "Body", subdivisions=1)
    for s, side in ((1, "L"), (-1, "R")):
        add(f"crayfish_antenna_{side}", lambda bm, pick, s=s: tube(bm, [
            (0.205, s * 0.034, 0.182), (0.25, s * 0.052, 0.19), (0.31, s * 0.083, 0.209), (0.4, s * 0.12, 0.23), (0.49, s * 0.152, 0.236), (0.58, s * 0.182, 0.226), (0.66, s * 0.204, 0.2)],
            [0.012, 0.0095, 0.0062, 0.005, 0.004, 0.0029, 0.0009], pick(6, 3)), solid_colour((CRAYFISH_COLOURS["claw"], CRAYFISH_COLOURS["dark"]), 0.45, seed=seed + 13),
            f"Antenna{side}", subdivisions=1)
        add(f"crayfish_stalk_{side}", lambda bm, pick, s=s: tube(bm, [(0.2, s * 0.034, 0.194), (0.232, s * 0.052, 0.208), (0.243, s * 0.057, 0.212)], [0.012, 0.0125, 0.0135], pick(8, 4)),
            solid_colour((CRAYFISH_COLOURS["shell"], CRAYFISH_COLOURS["dark"]), 0.4, seed=seed + 14), "Body", subdivisions=1)
        eye = lambda *grid: sphere(f"crayfish_eye_{side}", (0.249, s * 0.061, 0.215), 0.0165, *grid)
        low = eye(6, 4)
        bind(low, "Body")
        parts.append(baked_part(low.name, dense(eye(10, 7), 1, eye_detail((0.6, s * 0.6, 0.5), "#17110c", "#000000", sclera="#0a0705")), low, "smooth"))

    # The claws: the left a slim cutter, the right a heavy crusher; the outer finger opens.
    for side, (s, size, hand, palm, start, end) in hands.items():
        y, z = hand.y, hand.z
        w, h = palm[1] * 1.2, palm[2] * 1.3

        def arm(bm, pick, s=s, size=size, y=y, z=z):
            elbow, wrist = V((0.245, s * (0.07 + 0.66 * (abs(y) - 0.07)), 0.142)), V((0.312, y, z))
            loft(bm, [V((0.14, s * 0.055, 0.12)), V((0.18, s * 0.078, 0.13)), elbow.lerp(wrist, -0.25), elbow],
                 [(0.014 * size, 0.014 * size, 0.014 * size, 2), (0.02 * size, 0.018 * size, 0.018 * size, 2.2), (0.026 * size, 0.022 * size, 0.02 * size, 2.4), (0.018 * size, 0.016 * size, 0.016 * size, 2)], pick(10, 6))
            loft(bm, [elbow - V((0.004, 0, 0)), elbow.lerp(wrist, 0.3), elbow.lerp(wrist, 0.8), wrist + V((0.012, 0, 0))],
                 [(0.015 * size, 0.014 * size, 0.013 * size, 2), (0.025 * size, 0.022 * size, 0.02 * size, 2.3), (0.03 * size, 0.024 * size, 0.022 * size, 2.3), (0.018 * size, 0.015 * size, 0.015 * size, 2)], pick(10, 6))
            for a, b in pick((((0.222, 0.058, 0.165), (0.245, 0.045, 0.18)), ((0.29, 0.092, 0.17), (0.318, 0.076, 0.184)), ((0.275, 0.125, 0.165), (0.3, 0.142, 0.176))), ()):
                spike(bm, (a[0], s * a[1], a[2]), (b[0], s * b[1], b[2]), 0.006 * size, 5)
        add(f"crayfish_arm_{side}", arm, shell_detail(seed + 15, "claw"), f"Arm{side}")
        length = end - start
        xs = (0.312, 0.33, 0.312 + 0.35 * (start - 0.312), 0.312 + 0.75 * (start - 0.312), start, start + 0.35 * length, start + 0.75 * length, end)
        inner = (0, -0.05, -0.1, -0.16, -0.42, -0.5, -0.36, -0.02)  # the fixed finger bows inward, its tip hooking back out
        wide = (0.42, 0.72, 0.98, 1.0, 0.5, 0.36, 0.24, 0.03)
        deep = (0.6, 0.85, 1.05, 1.0, 0.72, 0.56, 0.4, 0.05)

        def palm_and_finger(bm, pick, s=s, y=y, z=z, w=w, h=h, xs=xs, start=start, length=length):
            loft(bm, [(x, y + s * w * o, z) for x, o in zip(xs, inner)], [(w * a, h * b, h * b, 2.3) for a, b in zip(wide, deep)], pick(14, 8))
            for k in pick(range(5), (1, 2)):  # teeth on the fixed finger's biting edge
                u = 0.1 + 0.17 * k
                bow = np.interp(u, [0, 0.35, 0.75, 1], [-0.42, -0.5, -0.36, -0.02]) + np.interp(u, [0, 0.35, 0.75, 1], [0.5, 0.36, 0.24, 0.03]) * 0.8
                p = V((start + u * length, y + s * w * bow, z))
                spike(bm, p, p + V((0.002, s * 0.16 * w * (1.3 if k in (1, 2) else 1), 0)), 0.1 * w, pick(5, 3))
            for k in pick(range(3), ()):  # spines along the palm's inner edge
                p = V((0.335 + 0.035 * k, y - s * w * 0.95, z + 0.2 * h))
                spike(bm, p, p + V((0.02, -s * 0.18 * w, 0.004)), 0.1 * w, 5)
        tips = lambda co, end=end, length=length: smoothstep(end - 0.3 * length, end - 0.1 * length, co[:, 0])
        add(f"crayfish_hand_{side}", palm_and_finger, claw_detail(seed + 16, tips), f"Hand{side}", subdivisions=3)

        def dactyl(bm, pick, s=s, y=y, z=z, w=w, h=h, start=start, length=length):
            us, bow = (-0.12, 0.05, 0.35, 0.75, 1.0), (0.5, 0.58, 0.62, 0.42, 0.06)
            loft(bm, [(start + u * length, y + s * w * o, z) for u, o in zip(us, bow)],
                 [(w * a, h * b, h * b, 2.2) for a, b in ((0.2, 0.4), (0.33, 0.62), (0.28, 0.5), (0.2, 0.36), (0.03, 0.05))], pick(10, 6))
            for k in pick(range(4), ()):
                u = 0.2 + 0.18 * k
                p = V((start + u * length, y + s * w * (np.interp(u, us, bow) - 0.22), z))
                spike(bm, p, p + V((0.002, -s * 0.14 * w, 0)), 0.09 * w, 5)
        add(f"crayfish_dactyl_{side}", dactyl, claw_detail(seed + 17, tips), f"Finger{side}")

    # Eight walking legs, each in two joints with a spur, the front two pairs ending in little pincers.
    for leg, (d, attach, knee, foot) in legs.items():
        root = attach - V((0, math.copysign(0.03, attach.y), 0))
        add(f"crayfish_thigh_{leg}", lambda bm, pick, root=root, attach=attach, knee=knee: tube(
            bm, [root, attach.lerp(knee, 0.3), attach.lerp(knee, 0.85), knee + (knee - attach) * 0.06], [0.013, 0.0185, 0.0165, 0.009], pick(7, 5)),
            shell_detail(seed + 18, "claw", spots=0.0008), f"Leg{leg}", subdivisions=1)
        bend = knee.lerp(foot, 0.42) + d * 0.009 + V((0, 0, 0.005))

        def shin(bm, pick, leg=leg, knee=knee, bend=bend, foot=foot):
            kept = pick((0, 1, 2, 3, 4), (0, 1, 2, 4))
            tube(bm, [(knee, knee.lerp(bend, 0.3), bend, bend.lerp(foot, 0.12), foot)[k] for k in kept], [(0.0105, 0.0142, 0.012, 0.0095, 0.0014)[k] for k in kept], pick(7, 5))
            if leg[1] in "12":
                spike(bm, bend.lerp(foot, 0.4), foot + V((0.014, 0, 0.012)), 0.0055, pick(5, 3))
        nail = lambda co, foot=np.array(foot): smoothstep(0.05, 0.02, np.linalg.norm(co - foot, axis=1))
        add(f"crayfish_shin_{leg}", shin, claw_detail(seed + 19, nail, 0.0006), f"Shin{leg}", subdivisions=1)
    return parts


def claw_detail(seed, tips, spots=0.0024):
    """The claws' rust-red armour, orange and worn toward ``tips(co)`` 0..1, knobbed on top."""
    base = shell_detail(seed, "claw", 0.36, spots)

    def detail(obj):
        base(obj)
        attribute = obj.data.color_attributes["paint"]
        rgba = np.empty(len(obj.data.vertices) * 4)
        attribute.data.foreach_get("color", rgba)
        rgba = rgba.reshape(-1, 4)
        rgba[:, :3] = mix(rgba[:, :3], srgb(CRAYFISH_COLOURS["tip"]), 0.8 * tips(coords(obj)))
        attribute.data.foreach_set("color", rgba.reshape(-1))
    return detail


# ---------------------------------------------------------------- doe

def doe_detail(masks, seed):
    """A red deer hind in summer coat: red-brown, darker along the spine, paling down the flanks to a cream belly, throat
    and inner legs, a pale rump patch, dark face and hooves; the hair is streaked along the body. ``masks``: per face of
    the source, which of its materials it was."""
    def detail(obj):
        co = coords(obj)
        names = obj.data.attributes["doe_mask"]
        tag = np.empty(len(obj.data.polygons), dtype=np.int32)
        names.data.foreach_get("value", tag)
        counts = np.zeros((len(co), len(masks)))
        for p, t in zip(obj.data.polygons, tag):
            for v in p.vertices:
                counts[v, t] += 1
        share = counts / counts.sum(axis=1, keepdims=True)
        part = lambda name: share[:, masks.index(name)] if name in masks else np.zeros(len(co))
        hard = np.clip(part("Hooves") + part("Eye_Lighter") + part("Eye_Black") + part("Eye_White"), 0, 1)
        streak = fractal(co * np.array([1.0, 0.32, 0.55]), 46.0, 3, seed)
        displace(obj, 0.0022 * streak * (1 - hard))
        nr = normals(obj)
        up = nr[:, 2]
        red, spine, pale = srgb("#8f5a33"), srgb("#4f3120"), srgb("#d9c19a")
        # the head faces -Y; metres
        z, y, x = co[:, 2], co[:, 1], np.abs(co[:, 0])
        albedo = mix(red, srgb("#a56c3f"), smoothstep(-0.2, 0.35, fractal(co, 4.0, 2, seed + 1)))
        body = smoothstep(0.62, 0.72, z)
        albedo = mix(albedo, spine, 0.75 * smoothstep(0.55, 0.95, up) * smoothstep(0.07, 0.015, x) * smoothstep(-0.55, -0.35, y))
        albedo = mix(albedo, srgb("#6b4429"), 0.55 * smoothstep(0.2, 0.8, up) * body)
        albedo = mix(albedo, pale, 0.85 * smoothstep(-0.25, -0.75, up) * smoothstep(0.55, 0.66, z))
        albedo = mix(albedo, srgb("#6f4a30"), 0.6 * smoothstep(0.55, 0.2, z))
        albedo = mix(albedo, pale, 0.8 * part("Main_Light"))
        albedo = mix(albedo, srgb("#33241a"), 0.9 * part("Main_Dark"))
        albedo = albedo * (1 + 0.38 * streak)[:, None]
        for name, colour in (("Hooves", "#1d1713"), ("Eye_Lighter", "#3a2213"), ("Eye_Black", "#060504"), ("Eye_White", "#e8e2d6")):
            albedo = mix(albedo, srgb(colour), part(name))
        paint(obj, albedo, 0.86 - 0.45 * np.clip(part("Eye_Lighter") + part("Eye_Black"), 0, 1) - 0.2 * part("Hooves"))
    return detail


def paint_doe(obj, metre, seed=SEEDS["doe"]):
    """Paint ``obj``, the doe's skinned source mesh, in place: ``metre`` is her shipped metres per world unit."""
    noise.seed_set(1)
    to_metres = obj.matrix_world.copy()
    for row in range(3):
        for column in range(4):
            to_metres[row][column] *= metre
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-6)  # the glTF's split normals
    bm.to_mesh(obj.data)
    bm.free()
    mesh = obj.data
    masks = [slot.material.name for slot in obj.material_slots]
    index = np.empty(len(mesh.polygons), dtype=np.int32)
    mesh.polygons.foreach_get("material_index", index)
    mesh.attributes.new("doe_mask", "INT", "FACE").data.foreach_set("value", index)
    mesh.polygons.foreach_set("material_index", np.zeros(len(index), dtype=np.int32))
    mesh.materials.clear()
    work = bpy.data.objects.new("doe_work", mesh.copy())
    bpy.context.scene.collection.objects.link(work)
    for group in obj.vertex_groups:
        work.vertex_groups.new(name=group.name)
    work.data.transform(to_metres)
    part = modelled_part("doe", work, "cloth", 2, doe_detail(masks, seed))
    part.sculpted = True
    unwrap([work], 0.006)
    material = bake([part], "greyhaven.wild.doe", ATLAS, SAMPLES, 0.012)
    bpy.data.objects.remove(part.high, do_unlink=True)
    low = work.data
    low.transform(to_metres.inverted())
    if low.attributes.get("doe_mask"):
        low.attributes.remove(low.attributes["doe_mask"])
    low.materials.clear()
    low.materials.append(material)
    obj.data = low
    low.name = obj.name
    bpy.data.objects.remove(work)
    bpy.data.meshes.remove(mesh)


SCULPTS = {"marsh-lurker": lurker_parts, "spider": spider_parts, "river-crayfish": crayfish_parts}


def sculpt(animal, obj, *arguments):
    """Build ``animal``'s parts round its rig's joints (``arguments``) and bake them into ``obj``'s mesh."""
    noise.seed_set(SEEDS[animal])
    parts = SCULPTS[animal](*arguments, SEEDS[animal])
    # the crayfish's approved shell has its occlusion in the colour only
    return assemble(parts, f"greyhaven.wild.{animal}", obj, occlusion=animal != "river-crayfish")
