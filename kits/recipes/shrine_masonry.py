"""The shrine kit's masonry (kits/shrine-kit.md, #981): the round arch, the broken wall and the fluted pillar and its stump,
laid and weathered like the monuments (docs/monuments.md, #975) so the two kits stand together in mmorpg's Wolfrun ruins.

The pieces keep the shrine's frame, modules, openings and collision boxes (``shrine.py``: metres, +Y up, front +Z, origin
at the module's base centre on the floor plane) and its fish-and-wave frieze and course layout. They are built in the
monuments' block language and baked by the monuments' recipe: this recipe hands ``monuments.py`` (the declared input
``monuments``) its own piece table, atlas page and node names and lets it run, as ``monuments.py`` itself points
``cliff_outcrop.generate_atlas`` at its table. So the arch's voussoirs, keystone, moulded imposts, spandrels, frieze
and cornice and the pillar's drums share the monuments' stone, bake, unwrap, hidden-face drop and levels of detail.

The shrine's stone props (#1000) take the same path, so they fit the art direction's budgets with their carving, chips,
ripples and barnacles in the baked normal map: the floor tile (flagstones over a mortar bed, one game block), the relic
altar (its frieze carved front and back, its teal inlay a separate emissive material on the game mesh), the fallen
blocks and drum, the silt drift and the shell stone with its clams. Their footprints, collision boxes, relic node and
light hint are those ``shrine.py`` shipped.

The arguments are those of ``monuments.py``: ``part`` (a piece of ``PARTS``, ``atlas`` or ``lod``). The inputs are
``monuments``, ``shrine`` and ``common`` (``kit_common.py``, which ``shrine.py`` binds) besides those ``monuments.py``
takes for the part.
"""
import math
import runpy

import bmesh
import bpy
from mathutils import Matrix, Vector, noise
from mathutils.bvhtree import BVHTree

RECIPE = "shrine-masonry-v2"
# In the build's order, which the atlas's numbered inputs follow: the masonry (#981), then the stone props (#1000).
PARTS = ("arch", "wall", "pillar", "pillar-broken", "floor", "altar", "fallen-blocks", "silt-drift", "shells")
PAGE = "shrine-stone"  # the masonry's atlas page and material
CELLS = {"arch": (0, 0, 1024), "wall": (1024, 0, 1024), "pillar": (0, 1024, 1024), "pillar-broken": (1024, 1024, 1024)}
PROPS_PAGE = "shrine-stone-props"  # the props' page and material
PROPS_CELLS = {"floor": (0, 0, 1024), "altar": (1024, 0, 1024), "fallen-blocks": (0, 1024, 512), "silt-drift": (512, 1024, 512),
               "shells": (1024, 1024, 512)}
# The props whose far levels are LOD0 collapsed rather than the masonry's voxel hull: scattered pieces, whose hull
# fuses them. The altar and the fallen blocks keep the hull, which holds their outline better.
COLLAPSED = ("floor", "silt-drift", "shells")
INLAY = "shrine-inlay-glow"  # the altar's emissive inlay: no bake, so it keeps its own material on every level
INLAY_COLOUR = (0.3, 0.95, 0.85)  # sRGB, shrine.py's TEAL
OWN_INPUTS = {"monuments", "shrine", "common"}
INSET = 0.012  # metres the opening's faces stand back from the arch's declared opening, so worn stone never reaches into it
RELIEF = 0.045  # how deep the frieze is cut, metres
BAKE_SAMPLES = 16  # more than the monuments' 4: the ring's and frieze's narrow joints speckle with fewer


def arch(M, S):
    a = S["ARCH"]
    w2, spring, top = a["width"] / 2, a["springline"], a["top"]
    r_in, r_out = a["radius"] + INSET, a["radius"] + a["ring"]
    f0, f1 = a["frieze"]
    half_t, J = S["WALL_T"] / 2, M["JOINT"]
    box, moulded, mapped, arc = M["box"], M["moulded"], mapped_block(M), M["arc"]
    blocks = []
    jamb = S["MODULE"] / 2 - w2 - INSET
    for side in (-1, 1):
        cx = side * (w2 + INSET + jamb / 2)
        blocks.append(box((jamb, 0.24, 2 * half_t + 0.06), 0.0, 301 + (side > 0), 90, density=34, amp=M["ARCH_AMP"], chips=0.024, at=(cx, 0.0),
                          stone=True, pale=0.55, bites=[((-side * jamb / 2, 0.24, half_t + 0.03), 0.06)]))
        blocks += M["ashlar"]((jamb, spring - 0.1 - 0.24, 2 * half_t), 0.24, (cx, 0.0), 303 + (side > 0), course=0.46, length=0.55, bites=0.3)
        body = jamb / 2 - 0.05
        blocks.append(moulded(body, [(body, spring - 0.1), (body, spring - 0.06), *arc(body, spring - 0.01, 0.05, -90, 0, 4)[1:], (body + 0.05, spring - 0.005), (body + 0.04, spring)],
                              305 + (side > 0), 160, depth_extra=half_t + 0.05 - (body + 0.05), at=(cx, 0.0), chips=0.018, moss=0.6))
    # The ring: nine voussoirs between joints, the keystone proud of the rest; its game mesh is the ring whole.
    stones = 9
    for i in range(stones):
        a0, a1 = math.pi * (1 - i / stones), math.pi * (1 - (i + 1) / stones)
        key = i == stones // 2
        ro, depth = (r_out + 0.1, half_t + 0.035) if key else (r_out, half_t)
        g0, g1 = J / 2 / r_in, J / 2 / r_in
        blocks.append(mapped(voussoir(r_in, ro, a1 + g1, a0 - g0, spring, depth), 311 + i, 90 if key else 0, grid=(12, 16, 18), sculpt_only=not key,
                             tint=0.05 * math.sin(i * 2.1), pale=0.7))
    blocks.append(mapped(voussoir(r_in, r_out, 0.0, math.pi, spring, half_t), 320, 900, grid=(8, 96, 10), low_only=True))
    # Spandrels between the ring and the frieze, two stones each side, and one game block each side.
    split = spring + 0.75
    for side in (-1, 1):
        for k, (y0, y1) in enumerate(((spring, split), (split, f0))):
            blocks.append(mapped(spandrel(side, r_out, spring, y0 + J / 2, y1 - J / 2, S["MODULE"] / 2 - J / 2, half_t - 0.01), 321 + 2 * k + (side > 0), 0,
                                 grid=(24, 24, 18), sculpt_only=True, tint=0.05 * (k - 0.5) * side, pale=0.55))
        blocks.append(mapped(spandrel(side, r_out, spring, spring, f0, S["MODULE"] / 2, half_t - 0.01), 325 + (side > 0), 300, grid=(14, 24, 8), low_only=True))
    # The frieze: two long stones carved with the shrine's fish and waves, one game block.
    length, height = S["MODULE"] - 0.08, f1 - f0 - 0.04

    def cut(x, y):
        u, v = x + S["MODULE"] / 2 - 0.04, y - f0 - 0.02
        return S["frieze_pattern"](u, v, height, length) if 0 <= u <= length and 0 <= v <= height else 0.0
    for i, (x0, x1) in enumerate(((-S["MODULE"] / 2, -0.35), (-0.35, S["MODULE"] / 2))):
        blocks.append(box((x1 - x0 - J, f1 - f0 - J, 2 * half_t), f0 + J / 2, 331 + i, 0, density=66, amp=0.0015, chips=0.012, at=((x0 + x1) / 2, 0.0),
                          stone=True, pale=0.5, sculpt_only=True, relief=(RELIEF, lambda x, y, c=(x0 + x1) / 2: cut(x + c, y)), moss=0.4))
    blocks.append(box((S["MODULE"], f1 - f0, 2 * half_t), f0, 333, 220, density=14, amp=0.001, chips=0.0, stone=True, low_only=True))
    # A cornice of three stones, the right one broken short; the first two share one game block.
    cornice = ((-S["MODULE"] / 2 - 0.05, -0.7), (-0.7, 0.85), (0.85, 1.55))
    for i, (x0, x1) in enumerate(cornice):
        stone = (x0 + J / 2, x1 - J / 2)
        broken = [((stone[1] - stone[0]) / 2 - 0.07, top, 0.2), 0.24] if i == 2 else None
        blocks.append(cornice_block(M, stone, f1, top, half_t, 341 + i, 0, bites=[(tuple(broken[0]), broken[1])] if broken else None, sculpt_only=i < 2))
    blocks.append(cornice_block(M, (cornice[0][0], cornice[1][1]), f1, top, half_t, 344, 500, low_only=True))
    h = half_t + 0.07
    crown = spring + a["radius"]
    proxy = S["proxy"]
    return blocks, {
        "module": {"width": S["MODULE"], "height": top, "depth": S["WALL_T"]},
        "opening": {"shape": "round-arch", "width": a["width"], "springline": spring, "crown": crown, "depth": S["WALL_T"],
                    "min": [-w2, 0, -half_t], "max": [w2, crown, half_t]},
        "collisionProxies": [proxy("left-jamb", "solid", (-S["MODULE"] / 2, 0, -h), (-w2, top, h)),
                             proxy("right-jamb", "solid", (w2, 0, -h), (S["MODULE"] / 2, top, h)),
                             proxy("crown", "solid", (-w2, crown, -h), (w2, top, h))]}


def cornice_block(M, span, y0, y1, half_t, seed, triangles, bites=None, **extra):
    """A cornice stone over ``span`` (x0, x1) from ``y0`` to ``y1``: a cyma under a projecting corona."""
    x0, x1 = span
    body = (x1 - x0) / 2 - 0.07
    profile = [(body, y0), (body, y0 + 0.03), *M["arc"](body, y0 + 0.08, 0.05, -90, 0, 4)[1:], (body + 0.065, y0 + 0.1), (body + 0.07, y0 + 0.11),
               (body + 0.07, y1 - 0.02), (body + 0.055, y1)]
    return M["moulded"](body, profile, seed, triangles, depth_extra=half_t - body, at=((x0 + x1) / 2, 0.0), chips=0.024, moss=1.0,
                        **({"bites": bites} if bites else {}), **extra)


def mapped_block(M):
    def mapped(shape, seed, triangles, grid, **extra):
        return M["block"]("mapped", seed, triangles, shape=shape, grid=grid, amp=M["ARCH_AMP"], chips=0.02, stone=True, **extra)
    return mapped


def voussoir(r_in, r_out, a_lo, a_hi, spring, half):
    """A wedge of the ring between angles ``a_lo`` and ``a_hi``: u across the ring, v round it, w through the wall."""
    def shape(u, v, w):
        r = r_in + (r_out - r_in) * (u + 1) / 2
        angle = a_lo + (a_hi - a_lo) * v
        return (r * math.cos(angle), max(spring, spring + r * math.sin(angle)), w * half)
    return shape


def spandrel(side, r_out, spring, y0, y1, edge, half):
    """The stone between the ring's back and the module's edge from ``y0`` to ``y1``, on the ``side`` of the arch."""
    def shape(u, v, w):
        y = y0 + (y1 - y0) * v
        back = math.sqrt(max(0.0, r_out * r_out - (y - spring) ** 2))
        return (side * (back + (edge - back) * (u + 1) / 2), y, w * half)
    return shape


def wall(M, S):
    """The broken wall: the shrine's courses and joints, every stone whose top stands above the break left out."""
    box, J, half_t = M["box"], M["JOINT"], S["WALL_T"] / 2
    blocks, tops = [], []
    courses = list(zip(S["COURSES"], S["COURSES"][1:]))
    laid = []
    for course, (y0, y1) in enumerate(courses):
        joints = S["course_joints"]("wall", S["MODULE"], course, -S["MODULE"] / 2, S["MODULE"] / 2)
        laid.append([(a0, a1) for a0, a1 in zip(joints, joints[1:]) if y1 <= S["wall_break"]((a0 + a1) / 2) + 1e-6])
    for course, ((y0, y1), kept) in enumerate(zip(courses, laid)):
        above = laid[course + 1] if course + 1 < len(laid) else []
        for a0, a1 in kept:
            key = f"wall/{course}/{a0:.3f}"
            proud = (S["rnd"](key, "out") - 0.5) * 0.012
            covered = any(b0 < a1 - 0.05 and b1 > a0 + 0.05 for b0, b1 in above)  # a stone at the break has lost a corner
            bites = [] if covered else [((((a1 - a0) / 2) * (1 if S["rnd"](key, "side") < 0.5 else -1), y1, half_t), 0.035 + 0.02 * S["rnd"](key, "size"))]  # shallow enough for the bake to reach
            blocks.append(box((a1 - a0 - J, y1 - y0 - J, 2 * half_t + proud), y0 + J / 2, 400 + len(blocks), 0, density=30, amp=M["ARCH_AMP"], chips=0.024 + 0.006 * course,
                              at=((a0 + a1) / 2, 0.0), stone=True, pale=0.6, sculpt_only=True, tint=(S["rnd"](key, "tint") - 0.5) * 2 * M["TINT"], bites=bites, moss=0.8))
            tops.append((a0, a1, y1))
        for x0, x1 in runs(kept):  # the game mesh: one block per course and unbroken run of stones
            blocks.append(box((x1 - x0, y1 - y0, 2 * half_t), y0, 480 + len(blocks), max(24, int((x1 - x0) * 40)), density=14, amp=M["ARCH_AMP"] * 0.5, chips=0.0,
                              at=((x0 + x1) / 2, 0.0), stone=True, low_only=True))
    h = half_t + 0.02
    proxies = []
    for i in range(4):  # one box per metre, as high as the wall stands over it (shrine.py's wall)
        x0, x1 = -2 + i, -1 + i
        top = max([y1 for a0, a1, y1 in tops if a0 < x1 and a1 > x0] + [0.6])
        proxies.append(S["proxy"](f"wall.{i}", "solid", (x0, 0, -h), (x1, top, h)))
    return blocks, {"module": {"width": S["MODULE"], "height": S["WALL_H"], "depth": S["WALL_T"]}, "collisionProxies": proxies}


def runs(spans):
    merged = []
    for a0, a1 in spans:
        if merged and abs(merged[-1][1] - a0) < 1e-6:
            merged[-1] = (merged[-1][0], a1)
        else:
            merged.append((a0, a1))
    return merged


def pillar_foot(M):
    """The square plinth and Attic base of the shrine's pillars; returns blocks and the base's top."""
    plinth = M["moulded"](0.4, [(0.4, 0.0), (0.4, 0.19), (0.385, 0.21), (0.37, 0.22)], 501, 90, chips=0.024, bites=[((0.4, 0.22, 0.4), 0.09)])
    base, top = M["attic_base"](0.27, 0.22, 502, 420, plinth=0.36)
    return [plinth, *base], top


def pillar(M, S):
    foot, base_top = pillar_foot(M)
    capital_from = S["WALL_H"] - 0.256 * 0.245 / 0.2
    capital, _ = M["doric_capital"](0.245, capital_from, 505, 360, 0.4, moss=0.6)
    drums = [M["drum"]((0.27, 0.262), base_top, 1.12, 511, 0, flute_from=base_top + 0.08),
             M["drum"]((0.262, 0.252), 1.12, 1.9, 512, 0, at=(0.004, -0.003)),
             M["drum"]((0.252, 0.245), 1.9, capital_from, 513, 0, flute_to=capital_from - 0.06, at=(-0.003, 0.002))]
    return foot + drums + capital, {"collisionProxies": [S["proxy"]("pillar", "solid", (-0.4, 0, -0.4), (0.4, S["WALL_H"], 0.4))]}


def pillar_broken(M, S):
    foot, base_top = pillar_foot(M)
    drums = [M["drum"]((0.27, 0.262), base_top, 1.12, 521, 0, flute_from=base_top + 0.08),
             M["drum"]((0.262, 0.258), 1.12, 1.6, 522, 0, top=0.24, at=(0.004, -0.003))]
    return foot + drums, {"collisionProxies": [S["proxy"]("pillar", "solid", (-0.4, 0, -0.4), (0.4, 1.75, 0.4))]}


# ---------------------------------------------------------------- the stone props (#1000)

GLTF_TO_BLENDER = Matrix(((1, 0, 0), (0, 0, -1), (0, 1, 0)))  # glTF (x, y up, z front) to Blender (x, -z, y)


def placement(S, yaw=0.0, pitch=0.0, roll=0.0, at=(0.0, 0.0, 0.0)):
    """``shrine.py``'s ``rotation`` (glTF axes: yaw about +Y, pitch about +X, roll about +Z, then ``at``) as a block's
    ``rotation`` (a Blender Euler) and ``at`` (Blender axes)."""
    turned = S["rotation"](yaw, pitch, roll).to_3x3()
    return {"rotation": tuple((GLTF_TO_BLENDER @ turned @ GLTF_TO_BLENDER.transposed()).to_euler()), "at": tuple(GLTF_TO_BLENDER @ Vector(at))}


def floor(M, S):
    """The plaza's 4 x 4 m tile: ``shrine.py``'s flagstones in four rows over a dark mortar bed, as one game block whose top
    is y = 0; the joints and the stones' uneven tops are baked."""
    box, J, rnd = M["box"], M["JOINT"], S["rnd"]
    blocks = [box((3.98, 0.16, 3.98), -0.2, 601, 0, density=8, amp=0.0, chips=0.0, dark=True, sculpt_only=True)]  # within the bake's reach of the top
    z_rows = [-2.0, -1.05, -0.1, 0.95, 2.0]
    for r, (z0, z1) in enumerate(zip(z_rows, z_rows[1:])):
        xs = S["course_joints"]("floor", S["MODULE"], r)
        for x0, x1 in zip(xs, xs[1:]):
            key = f"floor/{r}/{x0:.3f}"
            top = -0.015 * rnd(key, "top")
            blocks.append(box((x1 - x0 - S["GAP"], top + 0.16, z1 - z0 - S["GAP"]), -0.16, 610 + len(blocks), 0, density=24, amp=M["ARCH_AMP"], chips=0.03,
                              at=((x0 + x1) / 2, -(z0 + z1) / 2), stone=True, pale=0.6, moss=0.6, sculpt_only=True, tint=(rnd(key, "t") - 0.5) * 2 * M["TINT"]))
    width = S["MODULE"]  # the cut rounds about 1 cm off its edges, which leaves the 4 m module's tile, joints and all
    blocks.append(box((width, 0.19, width), -0.2, 609, 48, density=10, amp=0.0, chips=0.0, low_only=True))  # the cut lifts it a few mm: its top stays below y = 0
    return blocks, {"module": {"width": S["MODULE"], "depth": S["MODULE"], "height": 0.2, "top": 0.0},
                    "collisionProxies": [S["proxy"]("floor", "floor", (-2, -0.2, -2), (2, 0, 2))]}


def altar(M, S):
    """The relic altar: a dais, a body of two stones carved front and back with the fish-and-wave frieze, a top slab and the
    raised relic dish. The teal inlay (``inlay``) joins the game mesh after the bake."""
    box = M["box"]
    pattern = S["frieze_pattern"]

    def cut(x, y):  # the shrine's altar panel: 1.24 m by 0.5 m, from 0.26 m up
        u, v = x + 0.62, y - 0.26
        return pattern(u, v, 0.5, 1.24) if 0 <= u <= 1.24 and 0 <= v <= 0.5 else 0.0
    carved = dict(density=66, amp=0.0015, chips=0.012, stone=True, pale=0.5, moss=0.5, sculpt_only=True, relief=(0.03, cut))
    blocks = [
        box((1.8, 0.16, 1.3), 0.0, 701, 40, density=30, amp=M["ARCH_AMP"], chips=0.03, stone=True, pale=0.55, moss=0.8, bites=[((0.9, 0.16, 0.65), 0.07)]),
        box((1.4, 0.7, 0.45), 0.16, 702, 0, at=(0.0, -0.225), **carved),
        box((1.4, 0.7, 0.45), 0.16, 703, 0, at=(0.0, 0.225), rotation=(0.0, 0.0, math.pi), tint=0.02, **carved),
        box((1.4, 0.7, 0.9), 0.16, 704, 60, density=14, amp=M["ARCH_AMP"] * 0.5, chips=0.0, stone=True, low_only=True),
        box((1.56, 0.14, 1.06), 0.86, 705, 40, density=30, amp=M["ARCH_AMP"], chips=0.03, stone=True, pale=0.6, moss=1.0, bites=[((-0.78, 1.0, -0.53), 0.06)]),
        M["lathe"]([(0.01, 1.0), (0.3, 1.0), (0.3, 1.025), (0.27, 1.04), (0.2, 1.03), (0.01, 1.015)], 706, 0, segments=96, rings=160, amp=0.001, chips=0.006, moss=0.3),
    ]
    relic = [0.0, 1.03, 0.0]
    return blocks, {"footprint": {"width": 1.8, "depth": 1.3, "height": 1.04}, "relic": {"node": "relic", "position": relic},
                    "lights": [{"node": "relic", "kind": "point", "position": relic, "color": list(S["TEAL"]), "suggestedIntensityCandela": 6, "suggestedRange": 8}],
                    "collisionProxies": [S["proxy"]("altar", "solid", (-0.9, 0, -0.65), (0.9, 1.0, 0.65))]}


def fallen_blocks(M, S):
    """``shrine.py``'s three tumbled blocks and fallen fluted drum, chipped and worn as the monuments' stones."""
    box, rnd, proxy = M["box"], S["rnd"], S["proxy"]
    blocks, proxies = [], []
    laid = [((1.1, 0.6, 0.6), (-0.7, 0.25, 0.2), 0.4, 0.0, 0.12), ((0.8, 0.6, 0.55), (0.5, 0.2, -0.45), -0.9, 0.18, 0.0),
            ((0.9, 0.42, 0.75), (0.35, 0.12, 0.6), 1.3, 0.0, -0.32)]
    for i, (size, at, yaw, pitch, roll) in enumerate(laid):
        h = [s / 2 for s in size]
        corner = (h[0] * (1 if i % 2 else -1), h[1], h[2])
        # 4 cm smaller than shrine.py's, whose corners were chamfered: the same reach and the same proxies.
        blocks.append(box(tuple(s - 0.04 for s in size), -h[1] + 0.02, 801 + i, 50, density=34, amp=M["ARCH_AMP"] * 2, chips=0.04, stone=True, pale=0.6, moss=1.0,
                          tint=(rnd("ft", i) - 0.5) * 2 * M["TINT"], bites=[(corner, 0.1 + 0.04 * i)], **placement(S, yaw, pitch, roll, at)))
        r = max(size) / 2
        proxies.append(proxy(f"block.{i}", "solid", (at[0] - r * 0.8, 0, at[2] - r * 0.8), (at[0] + r * 0.8, at[1] + h[1], at[2] + r * 0.8)))
    blocks.append(M["lathe"]([(0.248, -0.36), (0.26, -0.348), (0.26, 0.348), (0.248, 0.36)], 811, 110, segments=200, rings=40, flutes=20, flute_depth=0.03,
                             flute_range=(-0.5, 0.5), chips=0.03, ends=True, moss=1.0, bites=[((0.2, 0.36, 0.12), 0.1)],
                             **placement(S, 0.35, 0.0, math.pi / 2, (-0.35, 0.2, -0.75))))
    proxies.append(proxy("drum", "solid", (-0.75, 0, -1.05), (0.05, 0.46, -0.45)))
    return blocks, {"footprint": {"width": 2.4, "depth": 2.2, "height": 0.9}, "collisionProxies": proxies}


def silt_drift(M, S):
    """``shrine.py``'s low rippled mound of silt: its lumps in the game mesh, its ripples baked."""
    lx, lz = 2.8, 1.8

    def shape(u, v, w):
        du, dw = u * math.sqrt(max(0.0, 1 - w * w / 2)), w * math.sqrt(max(0.0, 1 - u * u / 2))  # the square onto the disc
        r, a = min(1.0, math.hypot(du, dw)), math.atan2(dw, du)
        edge = 1 + 0.15 * noise.noise(Vector((math.cos(a) * 1.4, math.sin(a) * 1.4, 6.6)))
        x, z = du * edge * lx / 2, dw * edge * lz / 2
        lump = 0.65 + 0.35 * noise.noise(Vector((x * 1.1, z * 1.1, 4.2)))
        ripple = 0.06 * math.sin(x * 11 + 2.5 * noise.noise(Vector((x, z, 1.7))))
        top = -0.01 + 0.3 * (1 - r * r) ** 1.5 * (lump + ripple)  # the rim 1 cm down: deeper, the hidden-face drop takes it
        return (x, -0.08 + v * (top + 0.08), z)
    mound = M["block"]("mapped", 901, 1100, shape=shape, grid=(150, 3, 100), amp=0.0008, chips=0.0, moss=0.15, pale=0.0, tint=0.08)
    return [mound], {"footprint": {"width": lx, "depth": lz, "height": 0.3}, "collisionProxies": []}


def shells(M, S):
    """``shrine.py``'s shell stone: a lumpy stone crusted with barnacles (baked), and five ribbed clams round its foot."""
    rnd = S["rnd"]
    seed = Vector((rnd("shell-stone", "x") * 50, rnd("shell-stone", "y") * 50, rnd("shell-stone", "z") * 50))
    radius, scale, rough = 0.24, (1.3, 0.75, 1.0), 0.25

    def surface(d):
        return radius * (1 + rough * noise.noise(Vector(d).normalized() * 1.6 + seed))

    def stone(u, v, w):
        d = Vector((u, 2 * v - 1, w)).normalized()
        r = surface(d)
        return (d.x * r * scale[0], 0.12 + d.y * r * scale[1], d.z * r * scale[2])
    blocks = [M["block"]("mapped", 1001, 170, shape=stone, grid=(56, 40, 56), amp=0.002, chips=0.01, moss=0.8, pale=0.4, tint=-0.06)]
    for i in range(16):  # barnacles on the stone's upper half, cut into the bake
        a = 2 * math.pi * rnd("barnacle", i, "a")
        e = 0.25 + 1.0 * rnd("barnacle", i, "e")
        d = Vector((math.cos(a) * math.cos(e), math.sin(e), math.sin(a) * math.cos(e))).normalized()
        r = surface(d)
        p = Vector((d.x * r * scale[0], 0.12 + d.y * r * scale[1], d.z * r * scale[2]))
        s = 0.6 + 0.6 * rnd("barnacle", i, "s")
        axis = GLTF_TO_BLENDER @ d
        blocks.append(M["lathe"]([(0.026 * s, -0.01), (0.026 * s, 0.0), (0.012 * s, 0.03 * s), (0.008 * s, 0.022 * s), (0.003, 0.018 * s)], 1010 + i, 0,
                                 segments=24, rings=400, amp=0.0005, chips=0.002, moss=0.2, pale=0.8, tint=0.12, sculpt_only=True,
                                 rotation=tuple(Vector((0, 0, 1)).rotation_difference(axis).to_euler()), at=tuple(GLTF_TO_BLENDER @ p)))
    for i in range(5):  # clams round the stone's foot
        a = 2 * math.pi * (i + rnd("clam", i, "a") * 0.6) / 5
        R = 0.06 + 0.04 * rnd("clam", i, "r")

        def clam(u, v, w, R=R):
            t, f = 0.08 + 0.92 * (u + 1) / 2, math.radians(70) * w
            h = R * 0.45 * (1 - t * t) * (1 + 0.12 * math.cos(9 * f * 2))
            return (t * R * math.sin(f), -0.01 + v * (h + 0.01), t * R * math.cos(f))
        dist = 0.36 + 0.06 * rnd("clam", i, "d")
        blocks.append(M["block"]("mapped", 1030 + i, 24, shape=clam, grid=(18, 3, 24), amp=0.0003, chips=0.0, moss=0.1, pale=0.3, tint=0.22,
                                 **placement(S, a + math.pi / 2 + rnd("clam", i, "y"), 0.25 * (rnd("clam", i, "p") - 0.5), 0.0, (dist * math.cos(a), 0.0, dist * math.sin(a)))))
    return blocks, {"footprint": {"width": 0.9, "depth": 0.8, "height": 0.3}, "collisionProxies": []}


def inlay(low, name):
    """The altar's teal inlay, laid on its game mesh after the bake: a ring round the relic dish and a wave along the top
    slab's front, a few millimetres proud of the stone, in their own unbaked emissive material."""
    tree = BVHTree.FromObject(low, bpy.context.evaluated_depsgraph_get())
    bm = bmesh.new()

    def on_dish(r, angle):  # glTF (x, z) on the dish, onto the game mesh from above
        x, z = r * math.cos(angle), r * math.sin(angle)
        hit = tree.ray_cast(Vector((x, -z, 2.0)), Vector((0, 0, -1)))[0]
        return bm.verts.new((x, -z, (hit.z if hit else 1.035) + 0.003))

    segments, radii = 32, (0.205, 0.23, 0.255)
    rings = [[on_dish(r, math.tau * j / segments) for j in range(segments)] for r in radii]
    for inner, outer in zip(rings, rings[1:]):
        for j in range(segments):
            bm.faces.new((inner[j], outer[j], outer[(j + 1) % segments], inner[(j + 1) % segments]))

    def on_front(x, y):  # glTF (x, y) on the top slab's front face, onto the game mesh from in front
        hit = tree.ray_cast(Vector((x, -1.0, y)), Vector((0, 1, 0)))[0]
        return bm.verts.new((x, (hit.y if hit else -0.53) - 0.002, y))
    steps = 24
    for i in range(steps):
        x0, x1 = -0.7 + 1.4 * i / steps, -0.7 + 1.4 * (i + 1) / steps
        y0, y1 = 0.93 + 0.025 * math.sin(i * math.pi / 3), 0.93 + 0.025 * math.sin((i + 1) * math.pi / 3)
        bm.faces.new((on_front(x0, y0 - 0.008), on_front(x1, y1 - 0.008), on_front(x1, y1 + 0.008), on_front(x0, y0 + 0.008)))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(f"{name}_inlay")
    bm.to_mesh(mesh)
    bm.free()
    for polygon in mesh.polygons:  # face up and out
        if polygon.normal.z < 0 and polygon.center.z > 1.0 or polygon.normal.y > 0 and polygon.center.z < 1.0:
            polygon.flip()
    mat = bpy.data.materials.new(INLAY)
    mat.use_nodes = True
    bsdf = next(node for node in mat.node_tree.nodes if node.type == "BSDF_PRINCIPLED")
    linear = tuple(c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in INLAY_COLOUR) + (1.0,)
    bsdf.inputs["Base Color"].default_value = linear
    bsdf.inputs["Emission Color"].default_value = linear
    bsdf.inputs["Emission Strength"].default_value = 1.0  # emissiveFactor only: no KHR_materials_emissive_strength
    bsdf.inputs["Roughness"].default_value = 0.3
    mesh.materials.append(mat)
    for layer in low.data.uv_layers:  # a UV layer like the stone's, so the joined mesh keeps one
        mesh.uv_layers.new(name=layer.name)
    obj = bpy.data.objects.new(f"{name}_inlay", mesh)
    bpy.context.scene.collection.objects.link(obj)
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    low.select_set(True)
    bpy.context.view_layer.objects.active = low
    bpy.ops.object.join()  # the stone keeps material slot 0, which the levels and the atlas read
    low.data.set_sharp_from_angle(angle=math.radians(55))


BUILDERS = {"arch": arch, "wall": wall, "pillar": pillar, "pillar-broken": pillar_broken,
            "floor": floor, "altar": altar, "fallen-blocks": fallen_blocks, "silt-drift": silt_drift, "shells": shells}


def generate(output_path, arguments, inputs):
    part = arguments.get("part") if isinstance(arguments, dict) else None
    piece = arguments.get("piece") if part == "lod" else part
    if part != "atlas" and piece not in PARTS:
        raise ValueError(f"shrine masonry part must be one of {', '.join(PARTS)}, atlas or lod")
    M = runpy.run_path(inputs["monuments"])
    S = runpy.run_path(inputs["shrine"])
    S["use_common"](runpy.run_path(inputs["common"]))
    S = S["use_common"].__globals__  # run_path returns a copy of the module's globals; its functions keep the real ones, now with kit_common bound
    built = {name: BUILDERS[name](M, S) for name in PARTS}
    # monuments.py runs on this table: its pieces, page, node names and numbered atlas inputs.
    M = M["generate"].__globals__  # the real globals, so every function of monuments.py sees this table
    M.update(PIECES={name: dict(blocks=blocks, recenter=False) for name, (blocks, _) in built.items()}, PAGES={PAGE: CELLS, PROPS_PAGE: PROPS_CELLS},
             EDGES={name: cell[2] for name, cell in {**CELLS, **PROPS_CELLS}.items()}, NAME="shrine.", RECIPE=RECIPE, BAKE_SAMPLES=BAKE_SAMPLES,
             ATLAS_INPUTS=M["RECIPE_INPUTS"] | {f"{kind}{i}" for kind in ("colour", "normal", "rough") for i in range(len(PARTS))})
    expected = (M["ATLAS_INPUTS"] if part == "atlas" else {"source", *M["RECIPE_INPUTS"]} if part == "lod" else M["INPUTS"]) | OWN_INPUTS
    if set(inputs) != expected:
        raise ValueError(f"shrine masonry takes exactly the inputs {', '.join(sorted(expected))}")
    if part == "lod" and piece in COLLAPSED and arguments["level"] != "lod1":
        # The loose props' far levels are LOD0 collapsed, as their lod1 is, on LOD0's maps: a few loose stones fuse into a
        # voxel hull that loses their outline. Every loose piece keeps ISLAND_TRIANGLES, so the clams outlast the cut.
        return {**collapse_islands(output_path, arguments, inputs, M), "recipe": RECIPE}
    result = M["generate"](output_path, arguments, {name: inputs[name] for name in expected - OWN_INPUTS})
    if part not in ("atlas", "lod"):
        result.update(built[part][1])  # the shrine's own collision boxes, module and opening
    if part == "altar":
        result["triangles"] = with_inlay(output_path, M, f"{M['NAME']}{part}", built[part][1]["relic"]["position"])
    return {**result, "recipe": RECIPE}


def with_inlay(output_path, M, name, relic):
    """Lays the inlay on the baked altar's game mesh, adds the ``relic`` empty and exports LOD0 again; returns its triangles."""
    low = bpy.data.objects[name]
    inlay(low, name)
    empty = bpy.data.objects.new("relic", None)
    empty.location = tuple(GLTF_TO_BLENDER @ Vector(relic))
    bpy.context.scene.collection.objects.link(empty)
    bpy.ops.object.select_all(action="DESELECT")
    low.select_set(True)
    empty.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True, export_yup=True,
        export_texcoords=True, export_normals=True, export_tangents=False, export_vertex_color="NONE", export_image_format="AUTO",
        export_animations=False, export_skins=False, export_morph=False, export_cameras=False, export_lights=False, export_extras=False)
    return M["triangle_count"](low)


ISLAND_TRIANGLES = 8  # the least triangles a loose piece of a collapsed prop level keeps


def collapse_islands(output_path, arguments, inputs, M):
    """A far level of a loose prop: LOD0 welded and split into its loose pieces, each collapsed to its share of
    ``ratio`` but at least ``ISLAND_TRIANGLES``, the largest taking what the others keep over their share."""
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    bpy.ops.import_scene.gltf(filepath=inputs["source"])
    source = next(obj for obj in bpy.context.scene.objects if obj.type == "MESH")
    name = source.name
    before = M["triangle_count"](source)
    bm = bmesh.new()
    bm.from_mesh(source.data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5)
    bm.to_mesh(source.data)
    bm.free()
    bpy.ops.object.select_all(action="DESELECT")
    source.select_set(True)
    bpy.context.view_layer.objects.active = source
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.mesh.separate(type="LOOSE")
    bpy.ops.object.mode_set(mode="OBJECT")
    parts = sorted(bpy.context.selected_objects, key=lambda obj: (-M["triangle_count"](obj), obj.name))
    target = round(arguments["ratio"] * before)
    small = {obj: max(ISLAND_TRIANGLES, round(M["triangle_count"](obj) * arguments["ratio"])) for obj in parts[1:]}
    goals = {parts[0]: max(ISLAND_TRIANGLES, target - sum(small.values())), **small}
    for obj, goal in goals.items():
        M["collapsed"](obj, goal / max(1, M["triangle_count"](obj)))
    bpy.ops.object.select_all(action="DESELECT")
    for obj in parts:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    result = parts[0]
    result.name = result.data.name = name
    result.data.polygons.foreach_set("use_smooth", [True] * len(result.data.polygons))
    result.data.set_sharp_from_angle(angle=M["SHARP_ANGLE"])
    bpy.ops.object.select_all(action="DESELECT")
    result.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True, export_yup=True, export_texcoords=True, export_normals=True,
        export_tangents=False, export_vertex_color="MATERIAL", export_all_vertex_colors=False, export_animations=False, export_skins=False,
        export_morph=False, export_cameras=False, export_lights=False, export_extras=False)
    return {"part": "lod", "piece": arguments["piece"], "level": arguments["level"], "trianglesBefore": before, "triangles": M["triangle_count"](result),
            "islands": len(parts)}
