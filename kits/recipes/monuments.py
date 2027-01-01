"""Monuments (kits/monuments.md): an obelisk, a broken column and a fallen drum, an urn, a hooded statue, a memorial wall and two mausoleums.

The stone is the gravestones': the same scans, palette and medium weathering, from the helpers in ``gravestones.py`` (the
declared input ``gravestones``). Each piece is built as it would be laid: walls of dressed stones in level courses whose
joints shift from course to course, columns of fluted drums on moulded bases, pedestals and cornices turned from real
moulding profiles, and pitched roofs of stone slabs under a ridge. Each block is a dense worn sculpt with its own
decimated game mesh, so a joint is a real worn groove and a broken corner shapes the silhouette. Beyond the gravestones'
slabs and boxes, ``lathe`` turns a profile round +Y (or round a rectangle, for mouldings) and ``tube`` sweeps a limb. The
bake and atlas are those of ``cliff_outcrop.py`` (``outcrop``), with two small steps from ``limestone_rocks.py``
(``limestone``); the bake source adds cavity shading, per-stone tint, lichen, grain and soil low down.

Game-mesh faces no one can see (the joints between stones, the inside of the sealed tomb, anything below the ground) are
dropped before the unwrap, so the texels go to stone that shows. The baked maps pack into three atlas pages, one material
each (``PAGES``).

``mausoleum-walk-in`` is a real room. Its roof and ceiling are the separate piece ``mausoleum-walk-in-roof``, in the same
frame, so a game can hide them while a character is inside; the descriptor's ``interior`` gives the room's volume.

The arguments are ``part``: a piece, or ``atlas`` to pack the pieces' baked maps. Noise is ``mathutils.noise``, which holds
no random state, and the stone layout comes from ``numpy``'s legacy ``RandomState``. Blender coordinates are Z up with the
front towards -Y; blocks are authored +Y up with the front towards +Z, and the GLB is exported +Y up, front towards +Z,
with its origin on the ground at the footprint centre.
"""
import math
import runpy

import bmesh
import bpy
import numpy as np
from mathutils import Euler, Matrix, Vector, noise
from mathutils.bvhtree import BVHTree
from mathutils.interpolate import poly_3d_calc

RECIPE = "monuments-v2"
NAME = "monument_"  # the game mesh's node is NAME + the piece
RECIPE_INPUTS = {"outcrop", "limestone", "gravestones"}  # the recipes this one loads, also the inputs of a level (part "lod")
ARCH_AMP = 0.0025  # how uneven the big dressed surfaces are: more, and long edges start to wobble
DARK = (0.22, 0.26, 0.24, 1.0)  # the sealed door and the inside of the statue's hood, as a share of the stone colour
SHARP_ANGLE = math.radians(55)  # game-mesh edges above this stay hard
BAKE_CAGE, BAKE_REACH = 0.035, 0.09  # metres: how far out a bake ray starts and how far it may travel; the game mesh follows the sculpt
# closely, and a ray that started further out would begin inside an overhanging cap or the next stone
BAKE_SAMPLES = 4  # Cycles samples per bake texel
RELIEF_SHADE = 0.4  # how much darker a carving's cut ground is, so it reads at a distance
HEAL_ROUNDS = 40  # more than the widest empty patch needs, and a stop if a map ever bakes wholly black
ROOM = {"width": 4.2, "depth": 5.0, "height": 3.08, "floor": 0.28}  # the walk-in mausoleum's room, in metres
WALK_IN_CENTRE = 0.6  # the room's distance behind the origin, which is the centre of the stepped base
EAVE = 0.06  # a gable roof's thickness at its eaves: at zero its end faces collapse to lines, which the decimation can't reduce
JOINT = 0.007  # metres between neighbouring stones; their worn edges make the visible groove
TINT = 0.07  # how much one stone's colour may differ from the next, either way: small, so no chequer shows
COURSE, STONE = 0.55, 1.15  # a wall's course height and its stones' mean length, metres: about two to one
STONE_TRIANGLES = 8  # an ashlar wall's game-mesh triangles per square metre of its surface (at least 24)
FLUTE = {"fillet": 0.22}  # the flat strip between two flutes, as a share of a flute's width
# The bake source's extra layers: cavity darkening from ambient occlusion within ``reach`` metres, a fine grain, crusts
# of lichen on exposed stone and soil-coloured dirt up to ``soil`` metres. Colours are linear.
SURFACE = {"cavity": (0.6, 0.25), "crevice": (0.66, 0.05), "grain": (0.1, 38.0), "lichen": ((0.62, 0.58, 0.4), (0.78, 0.76, 0.68), 0.5),
           "soil": ((0.21, 0.17, 0.12), 0.55, 0.45)}
# Rays that test whether a game-mesh face can be seen: along its normal, then rings at these angles from it.
PROBE_RINGS = ((45, 8), (72, 10))
# A rebuilt game mesh (``rebuilt``): points round per flute, round a folded or lobed stone, and otherwise their spacing in
# metres; how far a profile may be simplified and the longest straight run between its rings; points round a limb.
LOW = {"flute": 4, "folds": 54, "spacing": 0.09, "tolerance": 0.004, "step": 1.0, "tube": 8}
TURNED = "turned"  # the face attribute marking a rebuilt game mesh's faces, which unwrap along their seams
MOSS = 0.7  # the painted moss's share of the gravestones': the game lays its own moss over the stone


def block(kind, seed, triangles, collide=None, moss=1.0, dark=False, at=(0.0, 0.0), rotation=None, **shape):
    return dict(kind=kind, seed=seed, triangles=triangles, collide=collide, moss=moss, dark=dark, at=at, rotation=rotation, **shape)


def box(size, base, seed, triangles, amp=0.005, chips=0.02, density=40, panel=False, **extra):
    return block("box", seed, triangles, size=size, base=base, amp=amp, chips=chips, density=density, panel=panel, **extra)


def slab(width, thickness, profile, seed, triangles, foot, grid=(56, 52, 10), panel=None, amp=0.004, **extra):
    return block("slab", seed, triangles, width=width, thickness=thickness, profile=profile, foot=foot, grid=grid, panel=panel, amp=amp, **extra)


def lathe(profile, seed, triangles, segments=72, rings=36, amp=0.004, chips=0.02, **extra):
    return block("lathe", seed, triangles, profile=profile, segments=segments, rings=rings, amp=amp, chips=chips, **extra)


def moulded(half, profile, seed, triangles, depth_extra=0.0, segments=None, rings=40, **extra):
    """A squared stone turned round a rectangle: ``profile`` is (half-width, height) from the bottom up along X, and the
    stone is ``depth_extra`` deeper on each side along Z. A pedestal, a plinth or a cornice."""
    if segments is None:
        segments = max(96, int((4 * half + 2 * depth_extra) * 2 * 60))
    return lathe(profile, seed, triangles, segments=segments, rings=rings, rect=(0.0, depth_extra), **extra)


def tube(path, seed, triangles, segments=16, **extra):
    return block("tube", seed, triangles, path=path, segments=segments, **extra)


def arc(cx, cy, radius, a0, a1, steps):
    """Profile points (r, y) round (cx, cy) from angle a0 to a1 in degrees, both included."""
    return [(cx + radius * math.cos(math.radians(a0 + (a1 - a0) * i / steps)), cy + radius * math.sin(math.radians(a0 + (a1 - a0) * i / steps))) for i in range(steps + 1)]


def entasis(bottom, top, y0, y1, steps=6):
    """A column shaft's swelling taper from radius ``bottom`` at ``y0`` to ``top`` at ``y1``."""
    return [(bottom - (bottom - top) * (i / steps) ** 1.6, y0 + (y1 - y0) * i / steps) for i in range(steps + 1)]


# ---------------------------------------------------------------- assemblies


def ashlar(size, base, at, seed, collide=None, along=None, course=COURSE, length=STONE, moss=1.0, pale=0.55, density=34, bites=0, per_m2=STONE_TRIANGLES, **extra):
    """A wall of dressed stones filling ``size`` (x, y, z authored) from height ``base``, centred at ``at``: level courses,
    stones about ``length`` long whose joints shift from course to course. Every stone goes through the wall."""
    rng = np.random.RandomState(seed)
    sx, sy, sz = size
    along = along or ("x" if sx >= sz else "z")
    run = sx if along == "x" else sz
    courses = max(1, round(sy / course))
    height = sy / courses
    stones = []
    for row in range(courses):
        cuts = [0.0]
        start = length * (0.35 + 0.3 * rng.rand()) if row % 2 else length * (0.8 + 0.3 * rng.rand())
        position = min(start, run)
        while position < run - 1e-6:
            cuts.append(position)
            position += length * (0.75 + 0.5 * rng.rand())
        cuts.append(run)
        if len(cuts) > 2 and cuts[-1] - cuts[-2] < 0.4 * length:  # no sliver at the end: the last stone runs on
            del cuts[-2]
        if len(cuts) > 2 and cuts[1] < 0.3 * length:
            del cuts[1]
        for a, b in zip(cuts, cuts[1:]):
            mid = (a + b) / 2 - run / 2
            proud = (rng.rand() - 0.5) * 0.006  # a stone sits a few millimetres in or out of its neighbours
            if along == "x":
                stone_size, offset = (b - a - JOINT, height - JOINT, sz + proud), (mid, 0.0)
            else:
                stone_size, offset = (sx + proud, height - JOINT, b - a - JOINT), (0.0, -mid)
            chunk = []
            if bites and rng.rand() < bites:  # an old knock off one top corner, shallow enough for the bake to reach
                cx = (stone_size[0] / 2) * (1 if rng.rand() < 0.5 else -1)
                cz = (stone_size[2] / 2) * (1 if rng.rand() < 0.5 else -1)
                chunk = [((cx, base + (row + 1) * height, cz), 0.03 + 0.025 * rng.rand())]
            stones.append(box(stone_size, base + row * height + JOINT / 2, seed * 101 + len(stones), 0,
                              density=density, amp=ARCH_AMP, chips=0.016, at=(at[0] + offset[0], at[1] + offset[1]), collide=collide, moss=moss,
                              stone=True, pale=pale, tint=(rng.rand() - 0.5) * 2 * TINT, bites=chunk, sculpt_only=True, **extra))
    # The game mesh is the whole wall, worn like its stones: separate stones' joints would be slits to see through.
    area = 2 * (sx * sy + sy * sz + sx * sz)
    return stones + [box(size, base, seed * 101 + 99, max(24, int(area * per_m2)), density=14, amp=ARCH_AMP * 0.5, chips=0.0, at=at, stone=True, low_only=True)]


def drum(radius, y0, y1, seed, triangles, flutes=20, depth=0.042, flute_from=None, flute_to=None, top=None, at=(0.0, 0.0), **extra):
    """One fluted drum of a column shaft, from ``y0`` to ``y1``, its ends chamfered so a joint reads as a groove."""
    bottom_r, top_r = radius if isinstance(radius, tuple) else (radius, radius)
    profile = [(bottom_r - 0.012, y0), (bottom_r, y0 + 0.012), *entasis(bottom_r, top_r, y0 + 0.03, y1 - 0.03, 4)[1:-1], (top_r, y1 - 0.012), (top_r - 0.012, y1)]
    if top is not None:
        profile = [(r, y) for r, y in profile if y < y1 - 0.02] + [(top_r, y1)]
    return lathe(profile, seed, triangles, segments=flutes * 10, rings=34, flutes=flutes, flute_depth=depth,
                 flute_range=(flute_from if flute_from is not None else y0 - 0.1, flute_to if flute_to is not None else y1 + 0.1),
                 ends=True, chips=0.022, broken_top=top or 0.0, at=at, **extra)


def attic_base(r, y0, seed, triangles, plinth=None, at=(0.0, 0.0), collide=None, **extra):
    """A square plinth under an Attic base (torus, scotia, torus) for a shaft of radius ``r``; returns blocks and the top."""
    s = r / 0.4
    plinth = plinth or r * 1.3
    p_top = y0 + 0.06 * s
    blocks = [moulded(plinth, [(plinth, y0), (plinth, p_top - 0.012 * s), (plinth - 0.012 * s, p_top)], seed, 120, chips=0.01, at=at, collide=collide, **extra)]
    torus_r = plinth - 0.01 * s
    profile = [(torus_r - 0.045 * s, p_top)]
    profile += arc(torus_r - 0.045 * s, p_top + 0.045 * s, 0.045 * s, -90, 90, 8)[1:]
    t = p_top + 0.09 * s
    profile += [(r + 0.045 * s, t), (r + 0.045 * s, t + 0.008 * s)]
    profile += [(r + 0.045 * s - 0.03 * s * math.sin(math.radians(a)), t + 0.008 * s + 0.022 * s * (1 - math.cos(math.radians(a)))) for a in range(20, 181, 20)]
    t2 = t + 0.052 * s
    profile += [(r + 0.035 * s, t2)]
    profile += arc(r + 0.035 * s - 0.022 * s, t2 + 0.022 * s, 0.022 * s, -90, 90, 6)[1:]
    t3 = t2 + 0.044 * s
    profile += [(r + 0.012 * s, t3), (r + 0.012 * s, t3 + 0.01 * s)]
    blocks.append(lathe(profile, seed + 1, triangles, segments=144, rings=60, chips=0.012, at=at, collide=collide, **extra))
    return blocks, t3 + 0.01 * s


def doric_capital(r, y0, seed, triangles, abacus, at=(0.0, 0.0), collide=None, **extra):
    """Necking ring, echinus and a square abacus over a shaft of radius ``r`` ending at ``y0``; returns blocks and the top."""
    s = r / 0.2
    profile = [(r, y0), (r, y0 + 0.03 * s), *arc(r + 0.012 * s, y0 + 0.042 * s, 0.012 * s, -90, 90, 4)[1:], (r + 0.004 * s, y0 + 0.056 * s)]
    profile += [(r + 0.004 * s + (abacus - 0.015 - r - 0.004 * s) * math.sin(math.radians(a)) ** 0.8, y0 + 0.056 * s + 0.1 * s * (1 - math.cos(math.radians(a)))) for a in range(15, 91, 15)]
    top = profile[-1][1]
    blocks = [lathe(profile, seed, triangles, segments=128, rings=60, chips=0.018, at=at, collide=collide, **extra)]
    blocks.append(moulded(abacus, [(abacus, top), (abacus, top + 0.1 * s - 0.01), (abacus - 0.01, top + 0.1 * s)], seed + 1, 100, chips=0.022, at=at, collide=collide, **extra))
    return blocks, top + 0.1 * s


def porch_column(x, y, r_bottom, r_top, y0, height, seed, collide):
    """A fluted column on an Attic base under a Doric capital, from ``y0`` to ``y0 + height`` at (x, y)."""
    at = (x, y)
    blocks, shaft_from = attic_base(r_bottom, y0, seed, 420, plinth=r_bottom * 1.02, at=at, collide=collide)
    capital_from = y0 + height - 0.256 * r_top / 0.2  # the capital's own height
    blocks.append(drum((r_bottom, r_top), shaft_from, capital_from, seed + 3, 1500, flutes=16, depth=0.026, flute_from=shaft_from + 0.08, flute_to=capital_from - 0.06, at=at, collide=collide, moss=0.5))
    capital, _ = doric_capital(r_top, capital_from, seed + 4, 520, r_bottom * 1.02, at=at, collide=collide, moss=0.6)
    return blocks + capital


def pitched_roof(cy, half, depth, eave, rise, seed, tympanum=0.09, tile_depth=0.85, thickness=0.09, moss=1.0):
    """A pediment roof over (±half, depth) from height ``eave``: a solid core whose gable ends are recessed tympana, raking
    cornices along them, rows of stone slabs on both slopes and a ridge stone."""
    pitch = math.atan2(rise, half)
    slope = math.hypot(half, rise)
    ridge = eave + rise
    core_depth = depth - 2 * tympanum
    blocks = [slab(2 * half, core_depth, ("gable", eave, rise), seed, 360, foot=eave - EAVE, grid=(110, 34, 110), amp=0.002, at=(0.0, cy), moss=moss * 0.6)]
    overhang = 0.1
    length = slope + overhang
    rows = max(1, round((depth + 0.08) / tile_depth))
    row = (depth + 0.08) / rows
    for side in (-1, 1):
        for i in range(rows):
            y = cy - (depth + 0.08) / 2 + (i + 0.5) * row
            blocks.append(box((length, thickness, row - JOINT), 0.0, seed + 10 + i * 2 + (side > 0), 40, density=30, amp=0.003, chips=0.02,
                              at=(side * length / 2 * math.cos(pitch), y, ridge - length / 2 * math.sin(pitch)), rotation=(0.0, side * pitch, 0.0),
                              stone=True, pale=0.7, tint=0.04 * math.sin(i * 2.3 + side), moss=moss))
        for end in (-1, 1):  # the raking cornices, in front of the tympana and under the slabs
            blocks.append(box((slope, 0.18, tympanum + 0.04), -0.18, seed + 60 + (end > 0) * 2 + (side > 0), 50, density=30, amp=0.002, chips=0.02,
                              at=(side * slope / 2 * math.cos(pitch), cy + end * (core_depth / 2 + (tympanum + 0.04) / 2), ridge - slope / 2 * math.sin(pitch)),
                              rotation=(0.0, side * pitch, 0.0), stone=True, pale=0.8, moss=moss * 0.5))
    blocks.append(box((0.17, 0.17, depth + 0.14), -0.085, seed + 70, 60, density=30, amp=0.002, chips=0.025,
                      at=(0.0, cy, ridge + thickness * 0.85), rotation=(0.0, math.pi / 4, 0.0), stone=True, pale=0.8, moss=moss))
    return blocks


def entablature(half, depth_extra, y0, seed, at=(0.0, 0.0), moss=0.6):
    """Architrave of two fasciae, a frieze and a projecting cornice round a rectangle; returns blocks and the top."""
    profile = [(half - 0.05, y0), (half - 0.05, y0 + 0.11), (half - 0.03, y0 + 0.12), (half - 0.03, y0 + 0.23)]
    frieze = [(half - 0.04, y0 + 0.23), (half - 0.04, y0 + 0.36)]
    cornice = [(half - 0.04, y0 + 0.36), *arc(half - 0.04, y0 + 0.40, 0.04, -90, 0, 4)[1:], (half + 0.03, y0 + 0.41), (half + 0.07, y0 + 0.41),
               (half + 0.08, y0 + 0.42), (half + 0.08, y0 + 0.49), (half + 0.06, y0 + 0.5)]
    blocks = [moulded(half, profile, seed, 420, depth_extra=depth_extra, at=at, chips=0.02, moss=moss),
              moulded(half, frieze, seed + 1, 260, depth_extra=depth_extra, at=at, chips=0.016, moss=moss),
              moulded(half, cornice, seed + 2, 620, depth_extra=depth_extra, at=at, chips=0.024, moss=moss)]
    return blocks, y0 + 0.5


def steps(cy, sizes, seed, triangles, density=18):
    """The two steps a mausoleum stands on, which are also its walkable floor, their corners knocked."""
    (lower, upper, back_lower, back_upper) = sizes
    lx, lz = lower[0] / 2, lower[2] / 2
    ux, uz = upper[0] / 2, upper[2] / 2
    return [box(lower, -0.1, seed, triangles, density=density, amp=ARCH_AMP, chips=0.03, at=(0.0, cy - back_lower), collide="floor", stone=True, pale=0.5,
                bites=[((lx, 0.08, lz), 0.22), ((-lx, 0.08, -lz), 0.16)]),
            box(upper, 0.08, seed + 1, triangles, density=density, amp=ARCH_AMP, chips=0.03, at=(0.0, cy - back_upper), collide="floor", stone=True, pale=0.5,
                bites=[((-ux, 0.26, uz), 0.18)])]


def door(x, y, width, height, base, seed, collide):
    """A sealed stone door of two panelled leaves in a moulded frame, flush with a wall whose front face is at ``y``."""
    leaf = width / 2
    blocks = []
    for side in (-1, 1):
        blocks.append(box((leaf - 0.01, height, 0.1), base, seed + (side > 0), 80, density=34, chips=0.01, amp=0.002, at=(x + side * leaf / 2, y + 0.1), dark=True, moss=0.15, collide=collide))
        for k, (lo, hi) in enumerate(((0.12, 0.42), (0.5, 0.9))):  # raised panels on the leaf, whose face is 5 cm behind the wall's
            blocks.append(box((leaf - 0.16, (hi - lo) * height, 0.03), base + lo * height, seed + 4 + k * 2 + (side > 0), 30, density=40, chips=0.006, amp=0.0015,
                              at=(x + side * leaf / 2, y + 0.04), dark=True, moss=0.1, stone=True, pale=0.3))
    frame = 0.12
    for side in (-1, 1):
        blocks.append(box((frame, height + frame, 0.06), base, seed + 10 + (side > 0), 60, density=40, chips=0.012, at=(x + side * (leaf + frame / 2), y - 0.02), stone=True, pale=0.7, moss=0.4))
    blocks.append(box((width + 2 * frame + 0.04, frame, 0.07), base + height, seed + 12, 60, density=40, chips=0.012, at=(x, y - 0.025), stone=True, pale=0.7, moss=0.4))
    return blocks


# ---------------------------------------------------------------- pieces


def sealed_mausoleum():
    cy = 0.35
    floor = 0.26
    blocks = steps(cy, ((5.0, 0.18, 6.3), (4.5, 0.18, 5.9), 0.35, 0.35), 151, 160, density=18)
    wall_top = floor + 2.75
    for side, seed in ((-1, 153), (1, 154)):
        blocks += ashlar((0.4, 2.75, 4.0), floor, (side * 1.75, cy), seed, collide="body", bites=0.15)
        blocks += ashlar((0.95, 2.75, 0.4), floor, (side * 1.075, cy - 1.8), seed + 2, collide="body", length=0.95, bites=0.1)
        blocks += porch_column(side * 1.4, cy - 2.65, 0.25, 0.205, floor, wall_top - floor, seed + 20, f"column-{'left' if side < 0 else 'right'}")
    blocks += ashlar((3.1, 2.75, 0.4), floor, (0.0, cy + 1.8), 159, collide="body", bites=0.15)
    blocks += [box((1.2, 0.6, 0.4), 2.41, 160, 200, density=34, amp=ARCH_AMP, at=(0.0, cy - 1.8), panel=True, collide="body", stone=True, pale=0.6, tint=0.03)]
    blocks += door(0.0, cy - 1.8 - 0.2, 1.2, 2.15, floor, 161, "body")
    top_blocks, top = entablature(2.25, 0.65, wall_top, 165, at=(0.0, cy - 0.3))
    return blocks + top_blocks + pitched_roof(cy - 0.3, 2.4, 5.95, top - 0.02, 0.72, 190)


def walk_in_body():
    cy, floor, height = WALK_IN_CENTRE, ROOM["floor"], ROOM["height"]
    blocks = [*steps(cy, ((6.6, 0.18, 8.3), (5.9, 0.18, 7.6), 0.6, 0.45), 165, 200),
              box((4.3, 0.02, 5.1), 0.26, 171, 40, density=16, amp=0.001, chips=0.0, at=(0.0, cy), moss=0.0, collide="floor")]
    for side, label, seed in ((-1, "left", 176), (1, "right", 177)):
        blocks += ashlar((0.45, height, 5.9), floor, (side * 2.325, cy), seed, collide=f"side-{label}", moss=0.6, bites=0.12, per_m2=10)
        blocks += ashlar((1.3, height, 0.45), floor, (side * 1.45, cy - 2.725), seed + 2, collide=f"pier-{label}", length=1.3, moss=0.6, bites=0.12, per_m2=10)
        blocks += porch_column(side * 1.95, cy - 3.45, 0.29, 0.235, floor, height, seed + 8, f"column-{'left' if side < 0 else 'right'}")
        for index, z in enumerate((-1.7, 0.0, 1.7)):
            blocks.append(box((0.14, height, 0.4), floor, 183 + index * 2 + (side > 0), 60, density=24, amp=0.002, chips=0.012, at=(side * 2.04, cy + z), moss=0.1, stone=True, pale=0.5))
    return blocks + ashlar((4.2, height, 0.45), floor, (0.0, cy + 2.725), 180, collide="back", moss=0.6, per_m2=10) + [
        box((1.6, 0.68, 0.45), floor + 2.4, 181, 200, density=34, amp=ARCH_AMP, at=(0.0, cy - 2.725), panel=True, moss=0.6, collide="lintel", stone=True, pale=0.6),
        box((1.25, 0.14, 2.3), floor, 172, 100, density=30, chips=0.012, at=(0.0, cy + 0.5), moss=0.15, collide="tomb", stone=True, pale=0.5),
        box((1.02, 0.66, 2.04), floor + 0.14, 173, 200, density=30, chips=0.012, at=(0.0, cy + 0.5), moss=0.15, collide="tomb", stone=True, pale=0.5),
        box((1.26, 0.12, 2.3), floor + 0.8, 174, 140, density=30, chips=0.012, at=(0.0, cy + 0.5), moss=0.15, collide="tomb", stone=True, pale=0.6, bites=[((0.63, 0.92, 1.15), 0.12)]),
        slab(2.6, 0.16, ("arched", 2.75, 0.25), 175, 280, foot=floor, grid=(90, 70, 8), panel=(0.75, 2.5, 1.0), at=(0.0, cy + 2.42), moss=0.1),
    ]


def walk_in_roof():
    cy, top = WALK_IN_CENTRE, ROOM["floor"] + ROOM["height"]
    top_blocks, roof_from = entablature(2.8, 0.7, top, 184, at=(0.0, cy - 0.35))  # its underside is the ceiling of the room and porch
    return top_blocks + pitched_roof(cy - 0.35, 2.9, 7.1, roof_from - 0.02, 0.98, 192)


def statue():
    bowed = (0.3, 2.36)
    cowl = [(0.118 * math.sin(a), 2.61 + 0.158 * math.cos(a), 0.158 + 0.016 * math.cos(a), 0.02) for a in (math.tau * i / 16 for i in range(17))]
    blocks = [
        moulded(0.525, [(0.525, -0.08), (0.525, 0.07), (0.505, 0.1)], 131, 120, collide="pedestal", chips=0.025, bites=[((0.52, 0.1, 0.52), 0.13)]),
        moulded(0.46, [(0.46, 0.1), (0.46, 0.12), *arc(0.46, 0.17, 0.05, -90, -180, 4)[1:], (0.4, 0.2), (0.4, 0.74), *arc(0.4, 0.78, 0.04, -90, 0, 3)[1:], (0.44, 0.8)],
                131, 260, collide="pedestal", chips=0.02),
        moulded(0.46, [(0.44, 0.8), (0.46, 0.82), (0.46, 0.86), (0.445, 0.88)], 133, 100, collide="pedestal", chips=0.022),
        lathe([(0.33, 0.88), (0.43, 0.92), (0.41, 1.2), (0.33, 1.72), (0.3, 2.0), (0.33, 2.2), (0.3, 2.33), (0.2, 2.42), (0.1, 2.46)], 134, 2600,
              segments=160, rings=60, folds=0.06, fold_top=2.3, squash=0.74, chips=0.012, amp=0.003, collide="figure"),
        lathe([(0.17, 2.3), (0.215, 2.46), (0.22, 2.62), (0.19, 2.76), (0.12, 2.87), (0.04, 2.94), (0.012, 2.96)], 139, 700,
              segments=96, rings=70, folds=0.018, fold_top=3.1, squash=0.86, chips=0.008, amp=0.002, bow=bowed, moss=0.25, collide="figure"),
        lathe([(0.02, 2.47), (0.1, 2.5), (0.125, 2.61), (0.1, 2.73), (0.02, 2.77)], 137, 80, segments=40, rings=60, squash=0.22, shift=(0.0, 0.178), chips=0.0, amp=0.0005, bow=bowed, dark=True, moss=0.0),
        tube(cowl, 138, 300, segments=14, bow=bowed, moss=0.25),
    ]
    for side, seed in ((-1, 135), (1, 136)):
        blocks += [tube([(side * 0.27, 2.24, 0.0, 0.1), (side * 0.33, 1.98, 0.02, 0.105), (side * 0.32, 1.78, 0.08, 0.1), (side * 0.2, 1.68, 0.24, 0.095), (side * 0.07, 1.64, 0.32, 0.098), (side * 0.0, 1.63, 0.345, 0.075)], seed, 560, segments=22, moss=0.25),
                   tube([(side * 0.3, 1.72, 0.11, 0.075), (side * 0.3, 1.5, 0.14, 0.075), (side * 0.29, 1.28, 0.15, 0.05)], seed, 160, segments=16, moss=0.25)]
    return blocks


def memorial_wall():
    blocks = [moulded(2.0, [(2.0, -0.1), (2.0, 0.06), (1.98, 0.08), (1.96, 0.1)], 141, 260, depth_extra=-1.63, collide="wall", chips=0.026,
                      bites=[((2.0, 0.1, 0.37), 0.16), ((-2.0, 0.1, -0.37), 0.12)])]
    blocks += ashlar((3.2, 1.35, 0.32), 0.1, (0.0, 0.0), 147, collide="wall", length=1.05, bites=0.2)
    blocks += [moulded(1.62, [(1.62, 1.45), (1.62, 1.52), (1.65, 1.55), (1.65, 1.6), (1.63, 1.62)], 148, 260, depth_extra=-1.42, collide="wall", chips=0.024,
                       bites=[((1.2, 1.62, 0.2), 0.14)])]
    blocks += [slab(2.3, 0.3, ("memorial", 1.95, 0.12), 142, 700, foot=1.6, grid=(110, 40, 12), at=(0.0, 0.0), collide="wall"),
               box((1.5, 0.92, 0.05), 0.35, 149, 160, density=48, chips=0.01, amp=0.0015, at=(0.0, -0.18), panel=(0.42, 1.2, 0.68), moss=0.3, stone=True, pale=0.6)]
    for side, seed in ((-1, 143), (1, 145)):
        blocks += ashlar((0.5, 1.95, 0.52), 0.1, (side * 1.85, 0.0), seed, collide="wall", course=0.65, length=0.5, bites=0.25)
        blocks.append(moulded(0.31, [(0.29, 2.05), (0.31, 2.07), (0.31, 2.13), (0.295, 2.17)], seed + 1, 120, depth_extra=0.01, at=(side * 1.85, 0.0), collide="wall", chips=0.025,
                              bites=[((side * 0.31, 2.17, 0.32), 0.1)]))
    return blocks


def obelisk():
    return [
        moulded(0.95, [(0.95, -0.1), (0.95, 0.09), (0.93, 0.12)], 101, 160, collide="base", chips=0.03, bites=[((0.95, 0.12, 0.95), 0.2)]),
        moulded(0.7, [(0.7, 0.12), (0.7, 0.38), (0.68, 0.42)], 102, 160, collide="base", chips=0.03, bites=[((-0.7, 0.42, 0.7), 0.15)]),
        moulded(0.53, [(0.53, 0.42), (0.53, 0.45), *arc(0.53, 0.5, 0.05, -90, -180, 4)[1:], (0.48, 0.52), (0.48, 0.92), *arc(0.48, 0.96, 0.04, -90, 0, 3)[1:],
                       (0.53, 0.98), (0.53, 1.02), (0.51, 1.04)], 103, 340, collide="base", chips=0.022, panel=(0.56, 0.9, 0.36)),
        lathe([(0.44, 1.04), (0.44, 1.06), (0.42, 1.08), (0.3, 4.3), (0.288, 4.31), (0.29, 4.32), (0.02, 4.78)], 104, 500, rect=(0.0, 0.0), segments=128, rings=26, chips=0.03, collide="shaft"),
    ]


def urn():
    profile = [(0.17, 0.89), (0.2, 0.905), (0.2, 0.935), (0.16, 0.955), (0.115, 0.99), (0.1, 1.03), *arc(0.1, 1.055, 0.025, -90, 90, 6)[1:], (0.11, 1.085),
               (0.17, 1.13), (0.25, 1.2), (0.32, 1.3), (0.355, 1.42), (0.36, 1.47), (0.345, 1.56), (0.3, 1.65), (0.22, 1.73), (0.16, 1.79), (0.15, 1.84),
               (0.19, 1.855), (0.205, 1.885), (0.195, 1.91), (0.17, 1.925), (0.165, 1.95), (0.12, 2.0), (0.07, 2.03), (0.05, 2.045), (0.062, 2.07), (0.05, 2.1), (0.012, 2.12)]
    blocks = [
        moulded(0.37, [(0.37, -0.06), (0.37, 0.04), (0.355, 0.06)], 121, 90, collide="urn", chips=0.02, bites=[((0.37, 0.06, -0.37), 0.08)]),
        moulded(0.29, [(0.29, 0.06), (0.29, 0.08), *arc(0.29, 0.12, 0.04, -90, -180, 3)[1:], (0.25, 0.14), (0.25, 0.75), *arc(0.25, 0.78, 0.03, -90, 0, 3)[1:], (0.29, 0.8), (0.29, 0.81)],
                121, 220, collide="urn", chips=0.018),
        moulded(0.31, [(0.29, 0.81), (0.31, 0.83), (0.31, 0.87), (0.3, 0.89)], 123, 90, collide="urn", chips=0.02),
        lathe(profile, 124, 2400, segments=144, rings=70, chips=0.012, gadroons=(18, 0.022, 1.1, 1.4), collide="urn"),
    ]
    for side, seed in ((-1, 125), (1, 126)):
        blocks.append(tube([(side * 0.15, 1.82, 0.0, 0.022), (side * 0.25, 1.85, 0.0, 0.024), (side * 0.31, 1.76, 0.0, 0.024), (side * 0.31, 1.64, 0.0, 0.022), (side * 0.28, 1.6, 0.0, 0.02)],
                           seed, 180, segments=12, moss=0.4))
    return blocks


def broken_column():
    """A pedestal of plinth, die and cap, an Attic base and three fluted drums, the top one snapped off."""
    base, shaft_from = attic_base(0.4, 1.01, 114, 760, plinth=0.52, collide="shaft")
    return [
        moulded(0.75, [(0.75, -0.1), (0.75, 0.1), (0.72, 0.125), (0.7, 0.14)], 111, 160, collide="pedestal", chips=0.03,
                bites=[((0.75, 0.14, 0.75), 0.2), ((-0.75, 0.14, 0.75), 0.13)]),
        moulded(0.56, [(0.56, 0.14), (0.56, 0.16), *arc(0.56, 0.21, 0.05, -90, -180, 4)[1:], (0.51, 0.24), (0.51, 0.82), *arc(0.51, 0.86, 0.04, -90, 0, 3)[1:], (0.56, 0.88), (0.56, 0.89)],
                112, 360, collide="pedestal", chips=0.022),
        moulded(0.61, [(0.585, 0.89), (0.61, 0.915), (0.61, 0.985), (0.595, 1.01)], 113, 160, collide="pedestal", chips=0.014, bites=[((-0.61, 1.01, -0.61), 0.09)]),
        *base,
        drum((0.4, 0.388), shaft_from, 2.2, 116, 1300, flute_from=shaft_from + 0.1, collide="shaft"),
        drum((0.386, 0.374), 2.2, 3.02, 117, 1250, at=(0.006, -0.004), collide="shaft"),
        drum((0.372, 0.362), 3.02, 3.67, 118, 1350, top=0.22,  # the break rises to about 3.8 m, as #550 shipped it
             at=(0.004, 0.006), collide="shaft"),
    ]


PIECES = {
    "obelisk": dict(blocks=obelisk()),
    "broken-column": dict(blocks=broken_column()),
    "column-drum": dict(blocks=[
        lathe([(0.376, -0.36), (0.39, -0.346), (0.39, 0.346), (0.376, 0.36)], 115, 1400, segments=200, rings=34, flutes=20, flute_depth=0.042, flute_range=(-0.5, 0.5), chips=0.03, ends=True,
              at=(0.0, 0.0, 0.39), rotation=(math.radians(88), 0.03, 1.35), collide="drum", bites=[((0.33, 0.36, 0.2), 0.14)]),
    ]),
    "urn": dict(blocks=urn()),
    "statue": dict(blocks=statue()),
    "memorial-wall": dict(blocks=memorial_wall()),
    "mausoleum-sealed": dict(blocks=sealed_mausoleum()),
    "mausoleum-walk-in": dict(blocks=walk_in_body(), recenter=False, interior=True),
    "mausoleum-walk-in-roof": dict(blocks=walk_in_roof(), recenter=False),
}
ATLAS = "atlas"
ATLAS_EDGE = 2048
# part "lod" makes a level of ``piece`` from its LOD0 GLB (the declared input ``source``). A near level (``hull`` false)
# is LOD0 collapsed to ``ratio``, as ``nature_lod.py``'s decimate does, on LOD0's baked maps. A far level cannot be: once
# its hidden faces are gone a wall is many open stone shells, and a collapse of open shells tears. It is instead a hull:
# the piece's stones rebuilt closed, fused by a voxel remesh at HULL_VOXELS cells across its widest side (fewer for
# lod3) and collapsed to ``ratio``, its colour LOD0's baked colour per vertex (COLOR_0) over the white SWATCH, a
# SWATCH-pixel square at the top-left of every atlas page with a flat normal.
LOD = "lod"
HULL_VOXELS = {"lod2": 100, "lod3": 80}
SWATCH = 16
HULL_BLUR = 8  # LOD0's colour is averaged over this many texels before it is sampled: a far level shows no grain
# The atlas pages, one material each, and where each piece's baked maps go on its page (top-left pixel and edge). The
# sealed tomb has a page of its own; the ruins' column, statue, wall and obelisk share one; the walk-in hall, its roof,
# the urn and the drum the third.
PAGES = {
    "monument": {"mausoleum-sealed": (0, 0, 2048)},
    "monument-ruin": {"broken-column": (0, 0, 1024), "statue": (1024, 0, 1024), "memorial-wall": (0, 1024, 1024), "obelisk": (1024, 1024, 1024)},
    "monument-hall": {"mausoleum-walk-in": (0, 0, 1024), "mausoleum-walk-in-roof": (1024, 0, 1024), "urn": (0, 1024, 1024), "column-drum": (1024, 1024, 1024)},
}
EDGES = {part: rect[2] for page in PAGES.values() for part, rect in page.items()}
INPUTS = {"outcrop", "limestone", "gravestones", "rockColour", "rockHeight", "mossColour"}
# part "bake" (#1024) bakes a level of ``piece`` (the declared input ``level``) from the piece's own sculpt and bake source,
# as LOD0 is baked, through lod_bake.py's ``bake_level`` (the input ``lodbake``): object-space normal, colour and ORM on
# the level's own unique UVs, at ``size`` texels.
BAKE = "bake"
BAKE_INPUTS = INPUTS | {"level", "lodbake"}
ATLAS_INPUTS = {"outcrop", "limestone", "gravestones"} | {f"{kind}{i}" for kind in ("colour", "normal", "rough") for i in range(len(PIECES))}


def validate(arguments, inputs):
    if type(arguments) is dict and arguments.get("part") == BAKE:
        if set(arguments) != {"schemaVersion", "part", "piece", "size", "samples", "margin"} or arguments["schemaVersion"] != 1 or arguments["piece"] not in PIECES:
            raise ValueError("a monuments bake takes {schemaVersion: 1, part: 'bake', piece, size, samples, margin}")
        if set(inputs) != BAKE_INPUTS:
            raise ValueError(f"a monuments bake takes exactly the declared inputs {', '.join(sorted(BAKE_INPUTS))}")
        return
    if type(arguments) is dict and arguments.get("part") == LOD:
        if (set(arguments) != {"schemaVersion", "part", "piece", "level", "ratio"} or arguments["schemaVersion"] != 1 or arguments["piece"] not in PIECES
                or arguments["level"] not in ("lod1", *HULL_VOXELS) or not (type(arguments["ratio"]) in (int, float) and 0.01 <= arguments["ratio"] <= 1)):
            raise ValueError(f"a monuments level takes {{schemaVersion: 1, part: 'lod', piece, level (lod1, {', '.join(HULL_VOXELS)}), ratio in 0.01..1}}")
        if set(inputs) != {"source", *RECIPE_INPUTS}:
            raise ValueError(f"a monuments level takes exactly the declared inputs source, {', '.join(sorted(RECIPE_INPUTS))}")
        return
    if type(arguments) is not dict or set(arguments) != {"schemaVersion", "part"} or arguments["schemaVersion"] != 1:
        raise ValueError("monuments arguments must be {schemaVersion: 1, part}")
    if arguments["part"] != ATLAS and arguments["part"] not in PIECES:
        raise ValueError(f"monuments part must be one of {', '.join(PIECES)} or {ATLAS}")
    expected = ATLAS_INPUTS if arguments["part"] == ATLAS else INPUTS
    if set(inputs) != expected:
        raise ValueError(f"monuments take exactly the inputs {', '.join(sorted(expected))}")
    if set(EDGES) != set(PIECES):
        raise ValueError("every monument piece needs exactly one place on an atlas page")


def smooth(lo, hi, x):
    t = max(0.0, min(1.0, (x - lo) / (hi - lo)))
    return t * t * (3 - 2 * t)


def top_edge(profile):
    kind, a, b = profile
    if kind == "gable":
        return lambda u: a + b * (1 - abs(u))
    if kind == "arched":
        return lambda u: a - b * abs(u) ** 2
    if kind == "memorial":
        return lambda u: a + b * math.sqrt(max(0.0, 1 - u * u)) * (1 - smooth(0.82, 1.0, abs(u)))
    raise ValueError(f"unknown profile {kind}")


def paint(bm, edges, cfg, G):
    """``wx`` as in the gravestones (R moss, G pale edge, B rain streak, A lettering), with streaks in patches so a long wall isn't striped."""
    seed = cfg["seed"]
    s = G["strength"](seed)
    weather = G["WEATHER"]
    wear, moss, erosion = min(1.0, weather["wear"] * s), min(1.0, weather["moss"] * s) * cfg["moss"], min(1.0, weather["erosion"] * s)
    pale_scale = cfg.get("pale", 1.0)
    bm.normal_update()
    colours = {}
    offset = Vector((seed * 1.3, seed * 0.7, seed * 2.9))
    for vert in bm.verts:
        p, n = vert.co, vert.normal
        up, back = smooth(0.25, 0.9, n.y), smooth(0.0, 0.9, -n.z)
        foot = 1 - smooth(0.02, 0.45, p.y)
        affinity = max(up, back * 0.75, foot * 0.85) + 0.12
        field = 0.5 + 0.8 * (noise.noise(p * 4.5 + offset) * 0.7 + noise.noise(p * 15 + offset) * 0.3)
        density = moss * MOSS * (0.35 + affinity)
        moss_mask = 1 - smooth(density - 0.12, density + 0.06, field)
        pale = smooth(0.9, 0.995, edges[vert]) * wear * pale_scale * (0.5 + 0.5 * smooth(-0.2, 0.3, noise.noise(p * 9 + offset)))
        vertical = 1 - smooth(0.5, 0.9, abs(n.y))
        run = noise.noise(Vector((p.x * 7, p.y * 0.9, p.z * 7)) + offset)
        patchy = smooth(0.0, 0.45, noise.noise(p * 0.9 + offset * 0.3))
        streak = vertical * wear * smooth(-0.05, 0.4, run) * (0.45 + 0.55 * smooth(0.0, 0.9, p.y)) * patchy
        letters = max(0.05, 1 - erosion * (0.45 + 0.9 * smooth(-0.4, 0.5, noise.noise(p * 7 + offset))))
        colours[vert] = (moss_mask, pale, streak, letters)
        vert.co += n * 0.006 * moss_mask
    layer = bm.loops.layers.float_color.new("wx")
    for face in bm.faces:
        for loop in face.loops:
            loop[layer] = colours[loop.vert]


def bow_verts(bm, bow):
    """Lean a part forward (towards authored +Z) about the X axis through height ``pivot``; ``bow`` is (angle, pivot)."""
    if not bow:
        return
    angle, pivot = bow
    c, s = math.cos(angle), math.sin(angle)
    for vert in bm.verts:
        y, z = vert.co.y - pivot, vert.co.z
        vert.co.y, vert.co.z = pivot + y * c - z * s, y * s + z * c


def bite(bm, edges, bites, seed):
    """Knock chunks off: every vertex inside a ragged sphere (centre, radius) sinks towards the block's middle until it
    leaves the sphere, so stone is only ever taken away. All of a bite's vertices sink the same way, so none cross."""
    middle = sum((v.co for v in bm.verts), Vector()) / len(bm.verts)
    for i, (centre, radius) in enumerate(bites):
        c = Vector(centre)
        inward = (middle - c).normalized()
        offset = Vector((seed * 0.7 + i, seed * 1.9, i * 3.1))
        for vert in bm.verts:
            d = vert.co - c
            if d.length >= radius * 1.4:
                continue
            ragged = radius * (1 + 0.22 * noise.noise(d * 2.5 / radius + offset) + 0.08 * noise.noise(vert.co * 18 + offset))
            if d.length >= ragged:
                continue
            b = d.dot(inward)  # |d + t inward| = ragged, the far root
            vert.co += inward * (-b + math.sqrt(max(0.0, b * b - (d.length_squared - ragged * ragged))))
            edges[vert] = max(edges[vert], 0.93)


def ring_points(segments, rect):
    """Unit directions round a ring: a circle (cos, sin), or for ``rect`` the corners and sides of a square, as (x, z, edge)."""
    if rect is None:
        return [(math.cos(math.tau * j / segments), math.sin(math.tau * j / segments), 0.0) for j in range(segments)]
    per_side = max(2, segments // 4)
    points = []
    for corner in range(4):
        a = math.radians(-45 + 90 * corner)
        for k in range(per_side):
            t = (k / per_side) * 2 - 1  # -1 at this corner, towards the next
            t = math.sin(t * math.pi / 2)  # bunched towards the corners, so worn arrises stay round
            cx, cz = math.sqrt(2) * math.cos(a), math.sqrt(2) * math.sin(a)
            nx, nz = math.sqrt(2) * math.cos(a + math.pi / 2), math.sqrt(2) * math.sin(a + math.pi / 2)
            x, z = cx + (nx - cx) * (t + 1) / 2, cz + (nz - cz) * (t + 1) / 2
            points.append((x, z, 0.97 * (1 - smooth(0.0, 0.06, min(abs(t + 1), abs(1 - t)) / 2))))
    return points


def simplified(profile, tolerance):
    """Douglas-Peucker: the profile's points that keep every other point within ``tolerance`` metres."""
    if len(profile) < 3:
        return list(profile)
    (r0, y0), (r1, y1) = profile[0], profile[-1]
    length = math.hypot(r1 - r0, y1 - y0) or 1e-9
    distances = [abs((r1 - r0) * (y0 - y) - (r0 - r) * (y1 - y0)) / length for r, y in profile[1:-1]]
    worst = max(range(len(distances)), key=distances.__getitem__)
    if distances[worst] <= tolerance:
        return [profile[0], profile[-1]]
    return simplified(profile[:worst + 2], tolerance)[:-1] + simplified(profile[worst + 1:], tolerance)


def low_segments(cfg):
    """Points round a turned stone's game mesh: enough for its flutes, folds or lobes, otherwise about every 7 cm."""
    if cfg.get("rect") is not None:
        return 8
    if cfg.get("flutes"):
        return cfg["flutes"] * LOW["flute"]
    if cfg.get("folds") or cfg.get("gadroons"):
        return LOW["folds"]
    widest = max(r for r, _ in cfg["profile"])
    return max(16, 4 * round(math.tau * widest / LOW["spacing"] / 4))


def lathe_shape(cfg, bm, edges, low=False):
    """A turned or squared stone round +Y; the profile is (radius, height) from the bottom up, or for ``rect`` (dx, dz) the
    half-width along X, the stone being dx and dz wider along X and Z. ``low`` builds the game mesh of the same stone:
    fewer points round, and only the profile's own corners (and the flutes' ends) up it."""
    profile, segments, rings, seed = cfg["profile"], cfg["segments"], cfg["rings"], cfg["seed"]
    flutes, depth, span = cfg.get("flutes", 0), cfg.get("flute_depth", 0.0), cfg.get("flute_range", (0.0, 0.0))
    folds, fold_top, squash, shift = cfg.get("folds", 0.0), cfg.get("fold_top", 0.0), cfg.get("squash", 1.0), cfg.get("shift", (0.0, 0.0))
    rect, broken_top, gadroons = cfg.get("rect"), cfg.get("broken_top", 0.0), cfg.get("gadroons")
    fillet = FLUTE["fillet"]
    points = []
    if low:
        segments = low_segments(cfg)
        kept = simplified(profile, LOW["tolerance"])
        stops = {y for y in (span[0], span[0] + 0.07, span[1] - 0.07, span[1]) if flutes and kept[0][1] < y < kept[-1][1]}
        if folds:
            stops |= {kept[0][1] + (kept[-1][1] - kept[0][1]) * i / 8 for i in range(1, 8)}
        if broken_top:
            stops |= {kept[-1][1] - 0.4, kept[-1][1] - 0.2}
        for (r0, y0), (r1, y1) in zip(kept, kept[1:]):
            cuts = sorted({0.0, *((y - y0) / (y1 - y0) for y in stops if y0 < y < y1)} | {i / max(1, int(math.hypot(r1 - r0, y1 - y0) / LOW["step"]) + 1) for i in range(1, int(math.hypot(r1 - r0, y1 - y0) / LOW["step"]) + 1)})
            points += [(r0 + (r1 - r0) * t, y0 + (y1 - y0) * t) for t in cuts]
        points.append(kept[-1])
    else:
        for (r0, y0), (r1, y1) in zip(profile, profile[1:]):
            steps = max(1, int(math.hypot(r1 - r0, y1 - y0) * rings))
            points += [(r0 + (r1 - r0) * s / steps, y0 + (y1 - y0) * s / steps) for s in range(steps)]
        points.append(profile[-1])
    worn_ends = cfg.get("ends") or cfg["rotation"]  # an upright stone's foot isn't worn, unless it is one drum of many
    sharp = [profile[-1], *([profile[0]] if worn_ends else [])]
    for a, b, c in zip(profile, profile[1:], profile[2:]):
        turn = abs(math.atan2(c[1] - b[1], c[0] - b[0]) - math.atan2(b[1] - a[1], b[0] - a[0]))
        if min(turn, math.tau - turn) > math.radians(25):
            sharp.append(b)
    top_y = profile[-1][1]
    around = ring_points(segments, rect)
    rows = []
    for r, y in points:
        ring_edge = 0.97 if any(math.hypot(r - p[0], y - p[1]) < 0.022 for p in sharp) else 0.0
        row = []
        for j, (c, s, corner) in enumerate(around):
            radius = r
            if flutes:  # round-bottomed channels between flat fillets, their ends rounded off
                across = abs((math.atan2(s, c) / math.tau * flutes) % 1.0 - 0.5) * 2 / (1 - fillet)  # 0 mid-channel, 1 at a fillet
                along = smooth(span[0], span[0] + 0.07, y) * (1 - smooth(span[1] - 0.07, span[1], y))
                radius -= depth * math.sqrt(max(0.0, 1 - across * across)) * math.sqrt(along)
            if gadroons:
                count, lobe, g0, g1 = gadroons
                band = smooth(g0, g0 + 0.06, y) * (1 - smooth(g1 - 0.1, g1, y))
                radius += lobe * band * (abs(math.cos(count * math.atan2(s, c) / 2)) ** 0.6 - 0.55)
            if folds:  # two waves, so the folds aren't evenly spaced
                angle = math.atan2(s, c)
                ripple = math.sin(13 * angle + y * 1.4) + 0.55 * math.sin(7 * angle - y * 0.9 + 1.3)
                radius *= 1 + folds * ripple * (1 - smooth(fold_top - 0.6, fold_top, y)) * (0.45 + 0.55 * (1 - smooth(0.9, 2.0, y)))
            height = y
            if broken_top and y > top_y - 0.4:
                height += jag(c, s, seed) * broken_top * smooth(top_y - 0.4, top_y, y)
            if rect is None:
                x, z = radius * c, radius * s * squash
            else:  # (c, s) lies on the unit square
                x, z = (radius + rect[0]) * c, (radius + rect[1]) * s
            vert = bm.verts.new((x + shift[0], height, z + shift[1]))
            edges[vert] = max(ring_edge, corner)
            row.append(vert)
        rows.append(row)
    return rows, len(around)


def jag(c, s, seed):
    """How far a broken top rises or falls at direction (c, s): two octaves of noise, so one side has snapped lower."""
    return noise.noise(Vector((c * 2.1 + seed, s * 2.1, seed))) + noise.noise(Vector((c * 6 + seed, s * 6, seed))) * 0.35 + 0.4 * c


def tube_shape(cfg, bm, edges, low=False):
    """A limb swept along (x, y, z, radius) points, its corners rounded by three passes of corner cutting (two, and fewer
    points round, for the game mesh)."""
    path = cfg["path"]
    for _ in range(2 if low else 3):
        cut = [path[0]]
        for a, b in zip(path, path[1:]):
            cut.append(tuple(0.75 * p + 0.25 * q for p, q in zip(a, b)))
            cut.append(tuple(0.25 * p + 0.75 * q for p, q in zip(a, b)))
        cut.append(path[-1])
        path = cut
    segments = LOW["tube"] if low else cfg["segments"]
    rows = []
    for i, point in enumerate(path):
        here = Vector(point[:3])
        ahead = (Vector(path[min(i + 1, len(path) - 1)][:3]) - Vector(path[max(i - 1, 0)][:3])).normalized()
        side = ahead.cross(Vector((0.0, 0.0, 1.0)) if abs(ahead.z) < 0.9 else Vector((1.0, 0.0, 0.0))).normalized()
        other = ahead.cross(side)
        row = []
        for j in range(segments):
            angle = math.tau * j / segments
            vert = bm.verts.new(here + (side * math.cos(angle) + other * math.sin(angle)) * point[3])
            edges[vert] = 0.0
            row.append(vert)
        rows.append(row)
    return rows, segments


def capped(bm, edges, rows, segments, cfg, low=False):
    """Close a lathe or tube's two ends with rings of quads round a small fan, so a broken top can be broken all over."""
    seed, broken = cfg["seed"], cfg.get("broken_top", 0.0)
    for end, row in ((0, rows[0]), (1, rows[-1])):
        centre = sum((v.co for v in row), Vector()) / segments
        outer = row
        # The game mesh's cap keeps a narrow outer ring: where a joint's groove shows it, the hidden middle can still go.
        for k in ((0.88, 0.5) if broken and end == 1 else (0.88,)) if low else (0.72, 0.45, 0.2):
            inner = []
            for v in row:
                co = centre + (v.co - centre) * k
                if end == 1 and broken:
                    d = (v.co - centre)
                    d.y = 0.0
                    direction = d.normalized() if d.length > 1e-6 else Vector((1.0, 0.0, 0.0))
                    co.y = centre.y + jag(direction.x, direction.z, cfg["seed"]) * broken * (0.55 + 0.45 * k) + 0.04 * noise.noise(co * 9 + Vector((seed, 0, 0)))
                nv = bm.verts.new(co)
                edges[nv] = 0.0
                inner.append(nv)
            for j in range(segments):
                a, b = outer[j], outer[(j + 1) % segments]
                c, d = inner[(j + 1) % segments], inner[j]
                bm.faces.new((a, b, c, d) if end == 1 else (d, c, b, a))
            outer = inner
        middle = bm.verts.new(sum((v.co for v in outer), Vector()) / segments)
        edges[middle] = 0.0
        for j in range(segments):
            tri = (outer[j], outer[(j + 1) % segments], middle)
            bm.faces.new(tri if end == 1 else tuple(reversed(tri)))


def rebuilt(cfg):
    """Whether a block's game mesh is its own shape built again at low resolution (turned stones and limbs, whose clean
    rings a decimation shreds), rather than its sculpt decimated (flat stones, and anything with a chunk knocked off)."""
    return cfg["kind"] in ("lathe", "tube") and not cfg.get("bites")


def block_mesh(name, cfg, G, low=False):
    """One block's dense mesh in piece space (Blender axes), or with ``low`` its game mesh (see ``rebuilt``): the same shape
    with only the broad unevenness and worn rounding of ``worn``, which the bake then fills in."""
    edges = {}
    kind = cfg["kind"]
    if kind in ("lathe", "tube"):
        bm = bmesh.new()
        rows, segments = (lathe_shape if kind == "lathe" else tube_shape)(cfg, bm, edges, low)
        for lower, upper in zip(rows, rows[1:]):
            for j in range(segments):
                bm.faces.new((lower[j], lower[(j + 1) % segments], upper[(j + 1) % segments], upper[j]))
        capped(bm, edges, rows, segments, cfg, low)
        amp, chips = (cfg["amp"], cfg["chips"]) if kind == "lathe" else (0.002, 0.006)
        if low:
            bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
            bm.normal_update()
            s = G["strength"](cfg["seed"])
            erosion = min(1.0, G["WEATHER"]["erosion"] * s)
            for vert in bm.verts:  # gravestones.worn without its chips, pits and cracks
                p = vert.co * 3.5 + Vector((cfg["seed"], cfg["seed"] * 1.7, cfg["seed"] * 2.3))
                broad = (noise.noise(p) * amp + noise.noise(p * 2.7) * amp * 0.45) * (1 + 2.5 * erosion)
                vert.co += vert.normal * (broad - 0.035 * erosion * smooth(0.72, 1.0, edges[vert]) ** 2)
            bow_verts(bm, cfg.get("bow"))
            # Seams for a turned stone's own unwrap (``unwrapped``): one line up its side, and round both ends.
            for lower, upper in zip(rows, rows[1:]):
                bm.edges.get((lower[0], upper[0])).seam = True
            for row in (rows[0], rows[-1]):
                for j in range(segments):
                    bm.edges.get((row[j], row[(j + 1) % segments])).seam = True
            turned = bm.faces.layers.int.new(TURNED)
            for face in bm.faces:
                face[turned] = 1
            return placed(bm, name, cfg)
    elif kind == "slab":
        bm = G["grid_box"](*cfg["grid"])
        top = top_edge(cfg["profile"])
        for vert in bm.verts:
            u, v, w = vert.co
            vert.co = Vector((u * cfg["width"] / 2, cfg["foot"] + (top(u) - cfg["foot"]) * v, w * cfg["thickness"] / 2))
            edges[vert] = sorted((abs(u), abs(w), v))[1]
        amp, chips = cfg["amp"], 0.02
    elif kind == "mapped":  # a grid box bent by ``shape(u, v, w)`` (u, w in -1..1, v in 0..1): a voussoir, a spandrel
        bm = G["grid_box"](*cfg["grid"])
        for vert in bm.verts:
            u, v, w = vert.co
            vert.co = Vector(cfg["shape"](u, v, w))
            edges[vert] = sorted((abs(u), abs(w), abs(2 * v - 1)))[1]
        amp, chips = cfg["amp"], cfg["chips"]
    else:
        x, y, z = cfg["size"]
        density = cfg["density"]
        bm = G["grid_box"](max(10, int(x * density)), max(6, int(y * density)), max(8, int(z * density)))
        for vert in bm.verts:
            u, v, w = vert.co
            vert.co = Vector((u * x / 2, cfg["base"] + v * y, w * z / 2))
            # v, not |2v - 1|, for a block on the ground: its foot sits on something, and a worn foot is a dark chamfer no
            # light reaches. A laid stone's every edge is a joint, worn like the rest.
            edges[vert] = sorted((abs(u), abs(w), abs(2 * v - 1) if cfg.get("stone") else v))[1]
        amp, chips = cfg["amp"], cfg["chips"]
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.normal_update()
    if sum(face.calc_center_median().dot(face.normal) * face.calc_area() for face in bm.faces) < 0:  # a bent grid can fool the recalc
        bmesh.ops.reverse_faces(bm, faces=bm.faces)
        bm.normal_update()
    for vert in bm.verts:
        vert.co += G["worn"](vert.co, vert.normal, edges[vert], cfg["seed"], amp, chips)
    if cfg.get("bites"):
        bite(bm, edges, cfg["bites"], cfg["seed"])
    relief = cfg.get("relief")
    carved = {}
    if relief:  # carving cut into the front (+Z) face: ``relief`` is (depth, cut(x, y) in 0..1), its cut ground darkened
        depth, cut = relief
        bm.normal_update()
        for vert in bm.verts:
            if vert.normal.z > 0.7:
                carved[vert] = cut(vert.co.x, vert.co.y)
                vert.co.z -= depth * carved[vert]
    paint(bm, edges, cfg, G)
    bow_verts(bm, cfg.get("bow"))
    bm.normal_update()
    panel = cfg.get("panel")
    if panel is True:
        panel = (cfg["base"] + 0.25 * cfg["size"][1], cfg["base"] + 0.9 * cfg["size"][1], cfg["size"][0] * 0.45)
    G["lettering_uvs"](bm, panel or None)
    shade = bm.loops.layers.float_color.new("shade")
    tint = cfg.get("tint", 0.0)
    colour = DARK if cfg["dark"] else (1 + tint * 1.1, 1 + tint, 1 + tint * 0.8, 1.0)  # a lighter stone is a touch warmer
    for face in bm.faces:
        for loop in face.loops:
            dim = 1 - RELIEF_SHADE * carved.get(loop.vert, 0.0)
            loop[shade] = (colour[0] * dim, colour[1] * dim, colour[2] * dim, 1.0)
    return placed(bm, name, cfg)


def placed(bm, name, cfg):
    """``bm`` as a mesh in piece space: authored +Y up, front +Z, turned to Blender's Z up, front -Y, then moved to the block's place."""
    for vert in bm.verts:
        y, z = vert.co.y, vert.co.z
        vert.co.y, vert.co.z = -z, y
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    at = cfg["at"]
    transform = Matrix.Translation((at[0], at[1], at[2] if len(at) > 2 else 0.0))
    if cfg["rotation"]:
        transform = transform @ Euler(cfg["rotation"]).to_matrix().to_4x4()
    mesh.transform(transform)
    return mesh


def shaded_material(name, inputs, seed, o, G):
    """The gravestones' bake source, tinted by each block's ``shade`` attribute, darkened in its cavities and joints, with a
    fine grain, crusts of lichen on exposed faces and soil-coloured dirt gathering low."""
    mat = G["sculpt_material"](name, inputs, seed, o)
    tree = mat.node_tree
    n, l = tree.nodes, tree.links
    bsdf = next(node for node in n if node.type == "BSDF_PRINCIPLED")
    source = bsdf.inputs["Base Color"].links[0].from_socket
    coords = n.new("ShaderNodeTexCoord")
    geometry = n.new("ShaderNodeNewGeometry")

    def vec(operation, a, b):
        node = n.new("ShaderNodeVectorMath")
        node.operation = operation
        for socket, value in zip(node.inputs, (a, b)):
            if isinstance(value, tuple):
                socket.default_value = value
            else:
                l.new(value, socket)
        return node.outputs[0]

    def scale(colour, factor):
        node = n.new("ShaderNodeVectorMath")
        node.operation = "SCALE"
        l.new(colour, node.inputs[0])
        l.new(factor, node.inputs["Scale"])
        return node.outputs[0]

    def ramp(value, lo, hi, to_lo=0.0, to_hi=1.0, smooth_step=True):
        node = n.new("ShaderNodeMapRange")
        if smooth_step:
            node.interpolation_type = "SMOOTHSTEP"
        l.new(value, node.inputs["Value"])
        node.inputs["From Min"].default_value, node.inputs["From Max"].default_value = lo, hi
        node.inputs["To Min"].default_value, node.inputs["To Max"].default_value = to_lo, to_hi
        return node.outputs[0]

    def mix(factor, a, b):
        node = n.new("ShaderNodeMix")
        node.data_type = "RGBA"
        l.new(factor, node.inputs["Factor"])
        for socket, value in ((node.inputs[6], a), (node.inputs[7], b)):
            if isinstance(value, tuple):
                socket.default_value = value
            else:
                l.new(value, socket)
        return node.outputs[2]

    def multiply(a, b):
        node = n.new("ShaderNodeMath")
        node.operation = "MULTIPLY"
        l.new(a, node.inputs[0])
        if isinstance(b, float):
            node.inputs[1].default_value = b
        else:
            l.new(b, node.inputs[1])
        return node.outputs[0]

    def noise_tex(scale_value, detail=3.0):
        node = n.new("ShaderNodeTexNoise")
        node.inputs["Scale"].default_value = scale_value
        node.inputs["Detail"].default_value = detail
        l.new(coords.outputs["Object"], node.inputs["Vector"])
        return node.outputs["Fac"]

    shade = n.new("ShaderNodeVertexColor")
    shade.layer_name = "shade"
    colour = vec("MULTIPLY", source, shade.outputs["Color"])
    # Cavities and joints: ambient occlusion of the sculpt alone, so the game mesh it is baked onto casts nothing.
    occlusion = n.new("ShaderNodeAmbientOcclusion")
    occlusion.only_local, occlusion.samples = True, 16
    occlusion.inputs["Distance"].default_value = SURFACE["cavity"][1]
    cavity = ramp(occlusion.outputs["AO"], 0.15, 1.0, SURFACE["cavity"][0], 1.0)
    colour = scale(colour, cavity)
    crevice = n.new("ShaderNodeAmbientOcclusion")  # and a short reach, for flutes, joints and the cut of a moulding
    crevice.only_local, crevice.samples = True, 16
    crevice.inputs["Distance"].default_value = SURFACE["crevice"][1]
    colour = scale(colour, ramp(crevice.outputs["AO"], 0.3, 1.0, SURFACE["crevice"][0], 1.0))
    # Grain: a fine speckle over the softened scan.
    amount, frequency = SURFACE["grain"]
    colour = scale(colour, ramp(noise_tex(frequency, 6.0), 0.3, 0.7, 1 - amount, 1 + amount, smooth_step=False))
    # Lichen: pale crusts in patches, on faces open to the sky and the rain, never deep in a joint.
    voronoi = n.new("ShaderNodeTexVoronoi")
    voronoi.inputs["Scale"].default_value = 14.0
    l.new(coords.outputs["Object"], voronoi.inputs["Vector"])
    spots = ramp(voronoi.outputs["Distance"], 0.42, 0.18)
    patches = ramp(noise_tex(1.6, 2.0), 0.5, 0.66)
    separate = n.new("ShaderNodeSeparateXYZ")
    l.new(geometry.outputs["Normal"], separate.inputs[0])
    open_sky = ramp(separate.outputs["Z"], -0.3, 0.6)
    exposed = ramp(occlusion.outputs["AO"], 0.75, 0.95)
    yellow, grey, strength = SURFACE["lichen"]
    lichen = multiply(multiply(multiply(spots, patches), multiply(open_sky, exposed)), strength)
    hue = mix(ramp(noise_tex(5.0, 2.0), 0.4, 0.6), (*yellow, 1.0), (*grey, 1.0))
    colour = mix(lichen, colour, hue)
    # Dirt: the foot takes on the soil's colour, up to an uneven line.
    soil, height, amount = SURFACE["soil"]
    position = n.new("ShaderNodeSeparateXYZ")
    l.new(coords.outputs["Object"], position.inputs[0])
    wobble = n.new("ShaderNodeMath")
    wobble.operation = "MULTIPLY_ADD"
    l.new(noise_tex(4.0, 2.0), wobble.inputs[0])
    wobble.inputs[1].default_value, wobble.inputs[2].default_value = 0.25, -0.12
    raised = n.new("ShaderNodeMath")
    raised.operation = "SUBTRACT"
    l.new(position.outputs["Z"], raised.inputs[0])
    l.new(wobble.outputs[0], raised.inputs[1])
    dirt = ramp(raised.outputs[0], height, 0.0, 0.0, amount)
    colour = mix(dirt, colour, (*soil, 1.0))
    l.new(colour, bsdf.inputs["Base Color"])
    return mat


def bake(sculpted, low, name, edge):
    """Cycles bakes colour, normal and roughness onto the game mesh, as ``cliff_outcrop.bake`` does for rocks but with a short
    reach: a building's rays must not start inside the walls and columns beside the surface they are baking."""
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device, scene.cycles.samples, scene.cycles.use_denoising, scene.cycles.seed = "CPU", BAKE_SAMPLES, False, 0
    mat = bpy.data.materials.new(f"{name}_rock")
    mat.use_nodes = True
    low.data.materials.append(mat)
    tree = mat.node_tree
    bsdf = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")
    target = tree.nodes.new("ShaderNodeTexImage")
    settings = scene.render.bake
    settings.use_selected_to_active, settings.cage_extrusion, settings.max_ray_distance, settings.margin = True, BAKE_CAGE, BAKE_REACH, 8
    images = {}
    for kind, label, colour, size in (("DIFFUSE", "colour", True, edge), ("NORMAL", "normal", False, edge), ("ROUGHNESS", "roughness", False, edge // 2)):
        image = bpy.data.images.new(f"{name}_{label}", size, size, alpha=False, float_buffer=False)
        image.colorspace_settings.is_data = not colour
        target.image = image
        tree.nodes.active = target
        bpy.ops.object.select_all(action="DESELECT")
        sculpted.select_set(True)
        low.select_set(True)
        bpy.context.view_layer.objects.active = low
        if kind == "DIFFUSE":
            settings.use_pass_direct, settings.use_pass_indirect, settings.use_pass_color = False, False, True
        bpy.ops.object.bake(type=kind, normal_space="TANGENT")
        images[label] = image
    tree.nodes.remove(target)
    colour, rough, normal = tree.nodes.new("ShaderNodeTexImage"), tree.nodes.new("ShaderNodeTexImage"), tree.nodes.new("ShaderNodeTexImage")
    colour.image, rough.image, normal.image = images["colour"], images["roughness"], images["normal"]
    tree.links.new(colour.outputs["Color"], bsdf.inputs["Base Color"])
    tree.links.new(rough.outputs["Color"], bsdf.inputs["Roughness"])
    normal_map = tree.nodes.new("ShaderNodeNormalMap")
    tree.links.new(normal.outputs["Color"], normal_map.inputs["Color"])
    tree.links.new(normal_map.outputs["Normal"], bsdf.inputs["Normal"])
    bsdf.inputs["Metallic"].default_value = 0.0
    return mat


def heal_all(G, image):
    """Fill every empty texel. Surfaces hidden under walls bake nothing, in patches wider than one ``heal`` reaches, and show where a worn edge exposes them."""
    found = G["heal"](image)
    for _ in range(HEAL_ROUNDS):
        if not G["heal"](image):
            break
    return found


def probes():
    """Ray directions in a face's frame (tangent, bitangent, normal): along the normal, then the rings of ``PROBE_RINGS``."""
    directions = [(0.0, 0.0, 1.0)]
    for tilt, count in PROBE_RINGS:
        t = math.radians(tilt)
        directions += [(math.sin(t) * math.cos(math.tau * (k + 0.5 * (tilt > 50)) / count), math.sin(t) * math.sin(math.tau * (k + 0.5 * (tilt > 50)) / count), math.cos(t)) for k in range(count)]
    return directions


def drop_hidden(obj):
    """Delete the game-mesh faces no one can see, so they take no texels: those wholly below the ground, and those from which
    every probe ray meets the piece itself (the joints between stones, the inside of the sealed tomb)."""
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.triangulate(bm, faces=bm.faces)  # a warped quad's own other half would block its rays
    bm.faces.ensure_lookup_table()
    bm.normal_update()
    tree = BVHTree.FromBMesh(bm)
    directions = probes()

    def blocked(origin, direction):
        hit = tree.ray_cast(origin, direction)
        if hit[0] is not None and hit[3] < 0.001:  # a neighbour folded against this face: look past it
            hit = tree.ray_cast(hit[0] + direction * 0.001, direction)
        return hit[0] is not None

    doomed = []
    for face in bm.faces:
        if max(v.co.z for v in face.verts) < -0.01:
            doomed.append(face)
            continue
        normal = face.normal
        if normal.length < 0.5:
            continue
        tangent = normal.orthogonal().normalized()
        bitangent = normal.cross(tangent)
        centre = face.calc_center_median()
        # From the middle and near each corner: a long triangle half under a neighbour still shows its other half.
        origins = [centre + normal * 0.002, *(v.co + (centre - v.co) * 0.12 + normal * 0.002 for v in face.verts)]
        if all(blocked(origin, tangent * x + bitangent * y + normal * z) for origin in origins for x, y, z in directions):
            doomed.append(face)
    bmesh.ops.delete(bm, geom=doomed, context="FACES")
    bm.to_mesh(obj.data)
    bm.free()
    obj.data.update()
    return len(doomed)


def unwrapped(obj):
    """UVs for the game mesh: a turned stone opens along its seams into a strip and two discs, everything else is
    smart-projected as ``cliff_outcrop.game_mesh`` does, and the islands are evened to one texel density and packed."""
    obj.data.uv_layers.new(name="UVMap")
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_mode(type="FACE")
    bm = bmesh.from_edit_mesh(obj.data)
    layer = bm.faces.layers.int.get(TURNED)
    turned = [face for face in bm.faces if layer is not None and face[layer]]
    for face in bm.faces:
        face.select_set(False)
    for face in turned:
        face.select_set(True)
    bmesh.update_edit_mesh(obj.data)
    if turned:
        bpy.ops.uv.unwrap(method="CONFORMAL", margin=0.004)
    bpy.ops.mesh.select_all(action="INVERT")
    if len(turned) < len(bm.faces):
        bpy.ops.uv.smart_project(angle_limit=math.radians(60), island_margin=0.004, area_weight=0.0, scale_to_bounds=False)
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.average_islands_scale()
    bpy.ops.uv.pack_islands(margin=0.004, rotate=True, shape_method="CONCAVE")
    bpy.ops.object.mode_set(mode="OBJECT")
    if obj.data.attributes.get(TURNED):
        obj.data.attributes.remove(obj.data.attributes[TURNED])
    return obj


def generate_atlas(output_path, inputs):
    """One quad per atlas page, each with its own material named after the page; the build moves every piece's UVs onto its page."""
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    parts = list(PIECES)

    def pack(page, kind, edge, colour):
        pixels = np.ones((edge, edge, 4), dtype=np.float32)
        scale = edge / ATLAS_EDGE
        for part, (x0, y0, cell) in PAGES[page].items():
            source = bpy.data.images.load(inputs[f"{kind}{parts.index(part)}"], check_existing=True)
            width, height = source.size
            expected = int(cell * scale)
            if (width, height) != (expected, expected):
                raise ValueError(f"{part}'s baked {kind} map is {width} x {height}, not {expected} x {expected}")
            data = np.empty(width * height * 4, dtype=np.float32)
            source.pixels.foreach_get(data)
            x, y = int(x0 * scale), int(y0 * scale)
            pixels[edge - y - height:edge - y, x:x + width] = data.reshape(height, width, 4)  # Blender's rows run bottom-up
        # The far levels' SWATCH, in the top-left cell's empty border (inset_uvs): white, flat and matte.
        side = max(1, int(SWATCH * scale))
        pixels[edge - side:edge, 0:side] = {"colour": (1.0, 1.0, 1.0, 1.0), "normal": (0.5, 0.5, 1.0, 1.0), "rough": (0.9, 0.9, 0.9, 1.0)}[kind]
        image = bpy.data.images.new(f"{page}-{kind}", edge, edge, alpha=False)
        image.colorspace_settings.is_data = not colour
        image.pixels.foreach_set(pixels.ravel())
        image.file_format = "PNG"
        image.pack()
        return image

    for index, page in enumerate(PAGES):
        mesh = bpy.data.meshes.new(f"{page}-atlas")
        mesh.from_pydata([(index * 2, 0, 0), (index * 2 + 1, 0, 0), (index * 2 + 1, 1, 0), (index * 2, 1, 0)], [], [(0, 1, 2, 3)])
        mesh.uv_layers.new(name="UVMap")
        mesh.update()
        mat = bpy.data.materials.new(page)
        mat.use_nodes = True
        tree = mat.node_tree
        bsdf = next(node for node in tree.nodes if node.type == "BSDF_PRINCIPLED")

        def texture(image):
            node = tree.nodes.new("ShaderNodeTexImage")
            node.image = image
            return node
        tree.links.new(texture(pack(page, "colour", ATLAS_EDGE, True)).outputs["Color"], bsdf.inputs["Base Color"])
        normal = tree.nodes.new("ShaderNodeNormalMap")
        tree.links.new(texture(pack(page, "normal", ATLAS_EDGE, False)).outputs["Color"], normal.inputs["Color"])
        tree.links.new(normal.outputs["Normal"], bsdf.inputs["Normal"])
        channels = tree.nodes.new("ShaderNodeSeparateColor")
        tree.links.new(texture(pack(page, "rough", ATLAS_EDGE // 2, False)).outputs["Color"], channels.inputs["Color"])
        tree.links.new(channels.outputs[1], bsdf.inputs["Roughness"])
        tree.links.new(channels.outputs[2], bsdf.inputs["Metallic"])
        mesh.materials.append(mat)
        obj = bpy.data.objects.new(f"{page}-atlas", mesh)
        bpy.context.scene.collection.objects.link(obj)
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.export_scene.gltf(filepath=output_path, export_format="GLB", use_selection=True, export_yup=True, export_texcoords=True, export_normals=True,
                              export_tangents=False, export_vertex_color="NONE", export_image_format="AUTO", export_animations=False, export_skins=False,
                              export_morph=False, export_cameras=False, export_lights=False, export_extras=False)
    return {"recipe": RECIPE, "part": ATLAS, "edge": ATLAS_EDGE, "pages": list(PAGES),
            "rects": {part: {"x": x, "y": y, "edge": cell, "page": index} for index, page in enumerate(PAGES) for part, (x, y, cell) in PAGES[page].items()}}


def piece_blocks(part, G):
    """A piece's blocks with their dense meshes, every dense point, and the shift that puts the footprint's centre at the origin."""
    cfg = PIECES[part]
    blocks = [(entry, block_mesh(f"{NAME}{part}_{i}", entry, G)) for i, entry in enumerate(cfg["blocks"])]
    points = np.concatenate([np.array([v.co[:] for v in mesh.vertices]) for entry, mesh in blocks if not entry.get("low_only")])
    shift = Vector((0.0, 0.0, 0.0))
    if cfg.get("recenter", True):
        shift = Vector((-float(points[:, 0].min() + points[:, 0].max()) / 2, -float(points[:, 1].min() + points[:, 1].max()) / 2, 0.0))
    return cfg, blocks, points, shift


def collapsed(obj, ratio):
    modifier = obj.modifiers.new("lod", "DECIMATE")
    modifier.decimate_type, modifier.ratio, modifier.use_collapse_triangulate = "COLLAPSE", min(1.0, ratio), True
    with bpy.context.temp_override(object=obj, active_object=obj):
        bpy.ops.object.modifier_apply(modifier=modifier.name)


def triangle_count(obj):
    obj.data.calc_loop_triangles()
    return len(obj.data.loop_triangles)


def srgb_to_linear(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def generate_lod(output_path, arguments, inputs):
    """One level of a piece (see ``LOD``)."""
    part, level, ratio = arguments["piece"], arguments["level"], arguments["ratio"]
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    bpy.ops.import_scene.gltf(filepath=inputs["source"])
    meshes = [obj for obj in bpy.context.scene.objects if obj.type == "MESH"]
    if len(meshes) != 1:
        raise ValueError(f"a monument piece has one mesh node, found {len(meshes)}")
    source = meshes[0]
    before = triangle_count(source)
    observations = {"recipe": RECIPE, "part": LOD, "piece": part, "level": level, "trianglesBefore": before}
    if level == "lod1":
        bm = bmesh.new()  # glTF splits vertices at UV and normal seams; weld them so the collapse sees one surface
        bm.from_mesh(source.data)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5)
        bm.to_mesh(source.data)
        bm.free()
        collapsed(source, ratio)
        result, colours = source, "MATERIAL"
    else:
        G = runpy.run_path(inputs["gravestones"])
        collection = bpy.context.scene.collection
        _, blocks, points, shift = piece_blocks(part, G)
        shell = G["linked"](f"{NAME}{part}_hull", G["combined"](f"{NAME}{part}_hull", [
            block_mesh(f"hull_{i}", entry, G, low=True) if rebuilt(entry) else G["decimated"](mesh, entry["triangles"], collection)
            for i, (entry, mesh) in enumerate(blocks) if not entry.get("sculpt_only")], shift), collection)
        widest = float(max(points[:, 0].max() - points[:, 0].min(), points[:, 1].max() - points[:, 1].min(), points[:, 2].max()))
        remesh = shell.modifiers.new("hull", "REMESH")
        remesh.mode, remesh.voxel_size, remesh.use_smooth_shade = "VOXEL", widest / HULL_VOXELS[level], False
        with bpy.context.temp_override(object=shell, active_object=shell):
            bpy.ops.object.modifier_apply(modifier=remesh.name)
        collapsed(shell, round(ratio * before) / max(1, triangle_count(shell)))
        observations["voxel"] = round(widest / HULL_VOXELS[level], 4)
        paint_hull(shell, source, part)
        shell.data.materials.clear()
        shell.data.materials.append(source.data.materials[0])
        bpy.data.objects.remove(source)
        result, colours = shell, "ACTIVE"
    observations["triangles"] = triangle_count(result)
    result.data.polygons.foreach_set("use_smooth", np.ones(len(result.data.polygons), dtype=bool))
    result.data.set_sharp_from_angle(angle=SHARP_ANGLE)
    bpy.ops.object.select_all(action="DESELECT")
    result.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True, export_yup=True, export_texcoords=True, export_normals=True,
        export_tangents=False, export_vertex_color=colours, export_all_vertex_colors=False, export_animations=False, export_skins=False,
        export_morph=False, export_cameras=False, export_lights=False, export_extras=False)
    return observations


def paint_hull(hull, source, part):
    """Each hull vertex takes the colour of LOD0's blurred baked colour at the nearest point of LOD0, as a linear COLOR_0,
    and every UV points at its page's white SWATCH (in the piece's own cell coordinates, which the build maps onto the page)."""
    image = next(node.image for node in source.data.materials[0].node_tree.nodes if node.type == "TEX_IMAGE" and not node.image.colorspace_settings.is_data)
    width, height = image.size
    pixels = np.empty(width * height * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    linear = srgb_to_linear(pixels.reshape(height, width, 4)[..., :3])
    linear = linear.reshape(height // HULL_BLUR, HULL_BLUR, width // HULL_BLUR, HULL_BLUR, 3).mean(axis=(1, 3))
    bm = bmesh.new()
    bm.from_mesh(source.data)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.faces.ensure_lookup_table()
    uv = bm.loops.layers.uv.active
    tree = BVHTree.FromBMesh(bm)
    mesh = hull.data
    colours = np.empty((len(mesh.vertices), 4), dtype=np.float32)
    rows, columns = linear.shape[:2]
    for vertex in mesh.vertices:
        location, _, index, _ = tree.find_nearest(vertex.co)
        face = bm.faces[index]
        weights = poly_3d_calc([loop.vert.co for loop in face.loops], location)
        u, v = sum((loop[uv].uv * w for loop, w in zip(face.loops, weights)), Vector((0.0, 0.0)))
        row, column = min(rows - 1, max(0, int(v * rows))), min(columns - 1, max(0, int(u * columns)))
        colours[vertex.index] = (*linear[row, column], 1.0)
    bm.free()
    attribute = mesh.color_attributes.new("Col", "FLOAT_COLOR", "POINT")
    attribute.data.foreach_set("color", colours.ravel())
    mesh.color_attributes.active_color = attribute
    mesh.color_attributes.render_color_index = mesh.color_attributes.active_color_index
    x, y, cell = next(rect for page in PAGES.values() for name, rect in page.items() if name == part)
    centre = SWATCH / 2
    swatch = ((centre - x) / cell, 1 - (centre - y) / cell)  # glTF's v runs down the image, Blender's up
    layer = mesh.uv_layers.new(name="UVMap")
    layer.data.foreach_set("uv", np.tile(np.array(swatch, dtype=np.float32), len(layer.data)))


def sculpt(part, inputs, o, G):
    """The piece's sculpt with its bake source (``shaded_material``), in the frame of its game mesh."""
    collection = bpy.context.scene.collection
    name = f"{NAME}{part}"
    cfg, blocks, points, shift = piece_blocks(part, G)
    sculpted = G["linked"](f"{name}_sculpt", G["combined"](f"{name}_sculpt", [mesh for entry, mesh in blocks if not entry.get("low_only")], shift), collection)
    sculpted.data.materials.append(shaded_material(f"{name}_sculpt", inputs, cfg["blocks"][0]["seed"], o, G))
    return cfg, blocks, points, shift, sculpted


def generate_bake(output_path, arguments, inputs):
    """A level of a piece baked from the piece's sculpt (see ``BAKE``)."""
    o, G, lod_bake = runpy.run_path(inputs["outcrop"]), runpy.run_path(inputs["gravestones"]), runpy.run_path(inputs["lodbake"])
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    *_, sculpted = sculpt(arguments["piece"], inputs, o, G)
    lows = [obj for obj in lod_bake["imported"](inputs["level"]) if obj.type == "MESH"]
    low, _, observations = lod_bake["bake_level"](lows, [sculpted], arguments["size"], arguments["samples"], arguments["margin"])
    bpy.data.objects.remove(sculpted)
    lod_bake["export_level"](low, output_path)
    return {**observations, "monuments": RECIPE, "piece": arguments["piece"], "source": "sculpt"}

def generate(output_path, arguments, inputs):
    validate(arguments, inputs)
    if arguments["part"] == LOD:
        return generate_lod(output_path, arguments, inputs)
    if arguments["part"] == BAKE:
        return generate_bake(output_path, arguments, inputs)
    o = runpy.run_path(inputs["outcrop"])
    part = arguments["part"]
    if part == ATLAS:
        return generate_atlas(output_path, inputs)
    limestone = runpy.run_path(inputs["limestone"])
    G = runpy.run_path(inputs["gravestones"])
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    collection = bpy.context.scene.collection
    name = f"{NAME}{part}"
    cfg, blocks, points, shift, sculpted = sculpt(part, inputs, o, G)

    reduced = G["combined"](f"{name}_reduced", [block_mesh(f"{name}_{i}_low", entry, G, low=True) if rebuilt(entry) else G["decimated"](mesh, entry["triangles"], collection)
                                                for i, (entry, mesh) in enumerate(blocks) if not entry.get("sculpt_only")], shift)
    while reduced.uv_layers:
        reduced.uv_layers.remove(reduced.uv_layers[0])
    while reduced.color_attributes:
        reduced.color_attributes.remove(reduced.color_attributes[0])
    reduced_object = G["linked"](f"{name}_reduced", reduced, collection)
    splinters = limestone["drop_splinters"](reduced_object)  # before the hidden faces go: a stone may show only two faces
    hidden = drop_hidden(reduced_object)
    low = unwrapped(reduced_object)
    low.data.set_sharp_from_angle(angle=SHARP_ANGLE)
    limestone["inset_uvs"](low)
    edge = EDGES[part]
    bake(sculpted, low, name, edge)
    empty_texels = {label: heal_all(G, bpy.data.images[f"{name}_{label}"]) for label in ("colour", "normal", "roughness")}
    bury = float(-points[:, 2].min())
    names = list(dict.fromkeys(entry["collide"] for entry, _ in blocks if entry["collide"]))  # blocks sharing a name share one box
    proxies = [G["collision"](box_name, [mesh for entry, mesh in blocks if entry["collide"] == box_name], shift) for box_name in names]
    bpy.data.objects.remove(sculpted)
    low.name = low.data.name = name
    bpy.ops.object.select_all(action="DESELECT")
    low.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True, export_yup=True,
        export_texcoords=True, export_normals=True, export_tangents=False, export_vertex_color="NONE", export_image_format="AUTO",
        export_animations=False, export_skins=False, export_morph=False, export_cameras=False, export_lights=False, export_extras=False)
    result = {"recipe": RECIPE, "part": part, "triangles": o["triangles"](low), "bakeEdge": edge, "bury": round(bury, 3), "fit": {"blocks": len(blocks), "weather": G["WEATHER"]},
              "splinterFaces": splinters, "hiddenFaces": hidden, "emptyTexels": empty_texels, **({"collisionProxies": proxies} if proxies else {})}
    if cfg.get("interior"):
        result["interior"] = {"roof": "mausoleum-walk-in-roof", "volume": {
            "center": [0.0, round(ROOM["floor"] + ROOM["height"] / 2, 3), round(-WALK_IN_CENTRE, 3)], "size": [ROOM["width"], ROOM["height"], ROOM["depth"]]}}
    return result
