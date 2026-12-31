"""The baked bodies of Greyhaven's bog toad, cave bat and marsh adder (#1299).

``wildlife.py`` declares this file as its Python input ``bodies`` beside ``sculpts`` (``wildlife_sculpts.py``), ``monsters``
and ``bake``, whose tools it uses (``use_tools``). None of the three is a walking quadruped, so the rigs stay
``wildlife.py``'s own and every body is built round the joints it is handed (Blender axes: +X forward, +Y the animal's left,
+Z up). They follow docs/kit-standard.md#creatures-and-characters: a simple mesh of rings along the bones, one material and
one atlas. Unlike the sculpts, the game mesh comes first: it is authored along the bones with its weights and unwrapped as it
is built, and a rounded, subdivided copy of it is raised and painted as the bake source. No CC0 source fits the rigs: the
Quaternius *Easy Enemy* frog is a long-legged tree frog and its snake a short upright cobra, and the pack has no bat.
"""
import math

import numpy as np
from mathutils import Vector, noise
from mathutils.bvhtree import BVHTree

TOOLS = ("V", "coords", "normals", "displace", "fractal", "cells", "smoothstep", "seg_distance", "mix", "srgb", "paint", "sphere", "hemisphere", "baked_light",
         "modelled_part", "Skin", "frames", "bind", "strokes", "assemble")
SEEDS = {"bog-toad": 12991, "cave-bat": 12992, "marsh-adder": 12993}


def use_tools(tools):
    """Bind the shared bake, the monsters recipe's tools and the sculpts' mesh builder (one dict of the three modules)."""
    globals().update({name: tools[name] for name in TOOLS})


# ---------------------------------------------------------------- shared

def openness_among(obj, tree, distance=0.12, rays=12):
    """Per-vertex ambient occlusion of ``obj`` by the whole animal at rest (``tree``), so a limb shades the flank it lies on."""
    directions, out = hemisphere(rays), []
    for p, n in zip(coords(obj), normals(obj)):
        n = V(n)
        turn, origin = n.to_track_quat("Z", "Y"), V(p) + n * 0.006
        out.append(sum(tree.ray_cast(origin, turn @ d, distance)[0] is None for d in directions) / rays)
    return np.array(out)


def painted(pieces):
    """The parts to bake from ``pieces``, each (game mesh, bump kind, subdivisions, rounding, ``detail(obj, openness)``) and
    shaded by all of them."""
    points, faces = [], []
    for low, *_ in pieces:
        faces += [tuple(len(points) + i for i in p.vertices) for p in low.data.polygons]
        points += [v.co.copy() for v in low.data.vertices]
    tree = BVHTree.FromPolygons(points, faces)
    parts = []
    for low, kind, subdivisions, rounded, detail in pieces:
        part = modelled_part(low.name, low, kind, subdivisions, lambda high: detail(high, openness_among(high, tree)), rounded=rounded)
        part.sculpted = True  # the rounded source stands off the game mesh: bake with the whole cage
        parts.append(part)
    return parts


def oval(centre, rise, side, width, up, down, full, around):
    """``around`` points round ``centre``, the first at the top: ``width`` to each side, ``up`` and ``down`` along ``rise``.
    ``full`` 2 is an ellipse, more is boxier."""
    out = []
    for k in range(around):
        a = 2 * math.pi * k / around
        c, s = math.cos(a), math.sin(a)
        out.append(centre + side * math.copysign(abs(s) ** (2 / full), s) * width + rise * math.copysign(abs(c) ** (2 / full), c) * (up if c > 0 else down))
    return out


def barrel(name, stations, around, weights, tips=(0.01, 0.01), cuts=()):
    """A closed game mesh of ovals across X, from the snout back: ``stations`` are (x, z, width, up, down, squareness) and
    ``weights(point, share of the way round from the top)`` a vertex's bones. ``cuts`` are the stations at which its island
    is cut, so a long body packs into a square atlas."""
    skin = Skin()
    rows = []
    for x, z, w, up, down, full in stations:
        points = oval(V((x, 0, z)), V((0, 0, 1)), V((0, 1, 0)), w, up, down, full, around)
        rows.append(skin.ring(points, [weights(p, k / around) for k, p in enumerate(points)]))
    for a, b in zip((0, *cuts), (*cuts, len(rows) - 1)):
        skin.strip(rows[a:b + 1], around // 2)
    skin.fan(rows[0], V((stations[0][0] + tips[0], 0, stations[0][1])))
    skin.fan(rows[-1], V((stations[-1][0] - tips[1], 0, stations[-1][1])))
    return skin.object(name)


def limb_skin(name, points, sizes, weights, first, around=6, foot=None):
    """A limb as one skin of rings along ``points``, ``sizes`` (half height along ``first``, half width) and ``weights`` (bone ->
    share) at each. ``foot`` (centre, outline of its sole, height of its instep, weights) closes it with a flat foot."""
    skin = Skin()
    rows = [skin.ring(oval(p, rise, side, w, h, h, 2, around), [held] * around)
            for p, (rise, side), (h, w), held in zip(points, frames(points, V(first)), sizes, weights)]
    inner = min(range(around), key=lambda k: (round(abs(sum(row[k].co.y for row in rows)), 5), k))
    skin.strip(rows, inner)
    skin.fan(rows[0], points[0])
    skin.fan(rows[-1], points[-1])
    if foot:
        centre, outline, instep, held = foot
        sole = skin.ring(outline, [held] * len(outline))
        skin.fan(sole, V((centre.x, centre.y, instep)))
        skin.fan(sole[::-1], V((centre.x, centre.y, 0.0)))
    return skin.object(name)


def toe_points(at, heading, toes, side, height=0.004):
    """Where ``toes`` (degrees out from ``heading``, length) end round ``at``; ``side`` 1 is the left foot."""
    return [V((at.x + r * math.cos(math.radians(heading + a)), at.y + side * r * math.sin(math.radians(heading + a)), height)) for a, r in toes]


def webbed(at, heading, toes, web, side, heel):
    """A foot's outline on the ground: its ``toes`` with the skin between them reaching ``web`` of the way, and a ``heel``."""
    spots = [(toes[0][0] - 95, heel)]
    for (a, length), after in zip(toes, (*toes[1:], None)):
        spots.append((a, length))
        if after:
            spots.append(((a + after[0]) / 2, web * (length + after[1]) / 2))
    spots.append((toes[-1][0] + 95, heel))
    return toe_points(at, heading, spots, side)


def handover(front, behind, a, b):
    """Weights that pass from ``behind`` to ``front`` between ``a`` and ``b`` along X, as ``barrel`` takes them."""
    def weights(p, _):
        share = float(smoothstep(a, b, p.x))
        return {front: share, behind: 1 - share}
    return weights


# ---------------------------------------------------------------- bog toad

TOAD_COLOURS = {"hide": "#6b5a35", "olive": "#7b7440", "dark": "#2a2113", "wart": "#a98d55", "belly": "#cdbb8a", "throat": "#d9bd62", "mouth": "#8a3f36", "gland": "#8f6a3c"}
# From the snout to the rump: x, z, half width, up, down, squareness. The jaw is a shell of its own under the head.
TOAD_TRUNK = ((0.326, 0.15, 0.052, 0.03, 0.011, 2.2), (0.311, 0.152, 0.09, 0.046, 0.015, 2.3), (0.275, 0.156, 0.117, 0.056, 0.021, 2.3), (0.228, 0.16, 0.13, 0.06, 0.027, 2.3),
              (0.18, 0.164, 0.132, 0.062, 0.036, 2.3), (0.135, 0.164, 0.128, 0.067, 0.055, 2.3), (0.085, 0.16, 0.134, 0.077, 0.078, 2.4), (0.025, 0.154, 0.145, 0.098, 0.099, 2.3),
              (-0.045, 0.15, 0.152, 0.108, 0.105, 2.2), (-0.115, 0.145, 0.145, 0.103, 0.1, 2.2), (-0.175, 0.136, 0.122, 0.081, 0.086, 2.1), (-0.222, 0.122, 0.082, 0.052, 0.06, 2.0),
              (-0.25, 0.112, 0.042, 0.026, 0.032, 2.0))
TOAD_JAW = ((0.319, 0.14, 0.055, 0.006, 0.02, 2.2), (0.3, 0.139, 0.09, 0.008, 0.034, 2.2), (0.25, 0.137, 0.116, 0.01, 0.045, 2.2), (0.19, 0.135, 0.123, 0.012, 0.052, 2.2),
            (0.13, 0.132, 0.114, 0.02, 0.053, 2.2), (0.085, 0.13, 0.09, 0.02, 0.045, 2.0))
TOAD_HAND = ((-38, 0.05), (-6, 0.064), (26, 0.062), (60, 0.046))
TOAD_FOOT = ((-30, 0.062), (-12, 0.09), (6, 0.118), (25, 0.104), (48, 0.07))


def toad_hide(seed, region):
    """Warty hide: warts in two sizes over folds in the relief; olive-brown with dark blotches, pale-topped warts and a cream
    belly. ``region(co, nr)`` gives how much of each point is belly (0..1), what else to paint over it, as [(share,
    colour), ...], and how far the warts may rise."""
    c = {k: srgb(v) for k, v in TOAD_COLOURS.items()}

    def detail(obj, openness):
        co, nr = coords(obj), normals(obj)
        belly, extras, warty = region(co, nr)
        big, _ = cells(co, 21.0, seed)
        small, _ = cells(co, 52.0, seed + 1)
        big, small = smoothstep(0.42, 0.1, big) * warty * (1 - belly), smoothstep(0.42, 0.14, small) * (0.35 + 0.65 * warty)
        displace(obj, 0.0085 * big + 0.0026 * small + 0.003 * fractal(co, 13.0, 3, seed + 2))
        blotch = smoothstep(0.03, 0.17, fractal(co, 7.5, 3, seed + 3)) * (1 - belly)
        albedo = mix(c["hide"], c["olive"], smoothstep(-0.15, 0.3, fractal(co, 4.0, 2, seed + 4)))
        albedo = mix(albedo, c["dark"], 0.74 * blotch)
        albedo = mix(albedo, c["dark"], 0.6 * smoothstep(0.02, 0.2, big) * smoothstep(0.6, 0.3, big))  # each wart's rim
        albedo = mix(albedo, c["wart"], 0.8 * smoothstep(0.35, 0.8, big) + 0.3 * small * (1 - big) * (1 - belly))
        albedo = mix(albedo, c["belly"], belly)
        albedo = mix(albedo, c["dark"], 0.45 * belly * smoothstep(0.16, 0.3, fractal(co, 20.0, 2, seed + 5)))
        for share, colour in extras:
            albedo = mix(albedo, srgb(colour), share)
        albedo = albedo * baked_light(obj, openness, 0.6, 0.35)
        paint(obj, np.maximum(albedo, 0.003), 0.52 - 0.12 * blotch + 0.08 * big, ao=False, openness=openness)
    return detail


def toad_trunk_region(co, nr):
    up, x, y = nr[:, 2], co[:, 0], np.abs(co[:, 1])
    belly = smoothstep(-0.2, -0.65, up) * smoothstep(0.16, 0.1, x)
    palate = smoothstep(-0.45, -0.75, up) * smoothstep(0.14, 0.18, x)
    gland = smoothstep(1.0, 0.55, np.hypot((x - 0.1) / 0.075, (y - 0.092) / 0.034)) * smoothstep(0.1, 0.4, up)
    stripe = smoothstep(0.013, 0.006, y + 0.004 * np.sin(x * 60)) * smoothstep(0.5, 0.8, up) * smoothstep(0.24, 0.18, x)
    lip = smoothstep(0.012, 0.005, np.abs(co[:, 2] - np.interp(-x, [-0.33, -0.25, -0.16], [0.146, 0.141, 0.14]))) * smoothstep(0.15, 0.2, x) * (1 - palate)
    nostril = smoothstep(0.009, 0.005, np.hypot(np.hypot(x - 0.322, y - 0.028), co[:, 2] - 0.177))
    mask = smoothstep(0.016, 0.008, np.abs(co[:, 2] - 0.178)) * smoothstep(0.1, 0.13, x) * smoothstep(0.2, 0.17, x) * smoothstep(0.1, 0.115, y)
    warty = (smoothstep(0.32, 0.12, x) * 0.85 + 0.15) * (1 - palate) * (1 - 0.6 * gland)
    return belly, [(0.9 * gland, TOAD_COLOURS["gland"]), (0.7 * stripe, TOAD_COLOURS["wart"]), (0.8 * mask, TOAD_COLOURS["dark"]), (palate, TOAD_COLOURS["mouth"]),
                   (0.85 * lip, TOAD_COLOURS["dark"]), (nostril, "#0b0805")], warty


def toad_jaw_region(co, nr):
    floor = smoothstep(0.35, 0.7, nr[:, 2])
    lip = smoothstep(0.133, 0.137, co[:, 2]) * (1 - floor)
    return 1 - floor, [(0.85 * smoothstep(-0.1, -0.7, nr[:, 2]), TOAD_COLOURS["throat"]), (0.7 * lip, TOAD_COLOURS["hide"]), (floor, TOAD_COLOURS["mouth"])], np.zeros(len(co))


def toad_leg_region(tips, attach):
    """Bars across the leg, counted from where it leaves the body, pale webbing and dark claws at ``tips``."""
    tips = [np.array(tip) for tip in tips]

    def region(co, nr):
        up, z = nr[:, 2], co[:, 2]
        bars = smoothstep(0.25, 0.7, np.sin(np.linalg.norm(co - np.array(attach), axis=1) * 105)) * smoothstep(0.0, 0.5, up) * smoothstep(0.018, 0.03, z)
        toe = np.min([np.linalg.norm(co - tip, axis=1) for tip in tips], axis=0)
        web = smoothstep(0.02, 0.012, z) * smoothstep(0.016, 0.03, toe)
        return 0.8 * smoothstep(-0.3, -0.8, up) * smoothstep(0.012, 0.03, z), \
            [(0.65 * bars, TOAD_COLOURS["dark"]), (0.35 * web, TOAD_COLOURS["wart"]), (0.7 * smoothstep(0.014, 0.009, toe), "#33261a")], 0.5 * smoothstep(0.03, 0.06, z)
    return region


def toad_eye(centre, s, seed):
    """A copper eye with a flat pupil under a heavy lid that carries on the hide."""
    c = {k: srgb(v) for k, v in TOAD_COLOURS.items()}

    def detail(obj, openness):
        co, nr = coords(obj), normals(obj)
        out = nr @ np.array(V((0.35, s * 0.9, 0.15)).normalized())
        lid = np.maximum(np.maximum(smoothstep(0.42, 0.52, nr[:, 2] + 0.25 * (1 - out)), smoothstep(-0.38, -0.5, nr[:, 2])), smoothstep(0.35, 0.2, out))
        albedo = mix(srgb("#c8772a"), srgb("#f0b040"), smoothstep(-0.2, 0.3, fractal(co, 90.0, 2, seed)))
        albedo = mix(albedo, srgb("#050403"), smoothstep(1.0, 0.8, np.hypot(nr @ np.array((0.93, -0.36 * s, 0)) / 0.5, (nr[:, 2] - 0.05) / 0.2)))
        albedo = mix(albedo, srgb("#1a120a"), 0.9 * smoothstep(0.02, 0.2, lid) * smoothstep(0.7, 0.4, lid))
        albedo = mix(albedo, mix(c["hide"], c["wart"], 0.35 * smoothstep(-0.1, 0.3, fractal(co, 45.0, 2, seed + 1))), smoothstep(0.4, 0.8, lid))
        displace(obj, 0.0035 * lid)
        paint(obj, np.maximum(albedo * baked_light(obj, openness, 0.4, 0.2), 0.003), 0.12 + 0.42 * lid, ao=False, openness=openness)
    return detail


def toad_parts(front, hind, seed):
    """``front`` and ``hind``: leg -> (direction, attachment, knee, end) at rest."""
    trunk = barrel("toad_trunk", TOAD_TRUNK, 12, handover("Head", "Body", 0.075, 0.165), cuts=(6,))
    # the parotoid glands swell behind the eyes, where they show in the outline
    co = coords(trunk)
    co[:, 2] += 0.012 * smoothstep(1.3, 0.2, np.hypot((co[:, 0] - 0.1) / 0.08, (np.abs(co[:, 1]) - 0.092) / 0.05)) * smoothstep(0.17, 0.2, co[:, 2])
    trunk.data.vertices.foreach_set("co", co.reshape(-1))
    trunk.data.update()

    def jaw_weights(p, round_):
        """The jaw hangs from its hinge, and its underside, the pouch, swells with the throat."""
        hinge = float(smoothstep(0.1, 0.18, p.x))
        pouch = float(smoothstep(0.32, 0.45, 0.5 - abs(round_ - 0.5)) * smoothstep(0.1, 0.17, p.x) * smoothstep(0.32, 0.26, p.x))
        return {"Throat": pouch, "Jaw": hinge * (1 - pouch), "Body": (1 - hinge) * (1 - pouch)}
    pieces = [(trunk, "skin", 4, 0.75, toad_hide(seed, toad_trunk_region)),
              (barrel("toad_jaw", TOAD_JAW, 8, jaw_weights), "skin", 4, 0.75, toad_hide(seed + 10, toad_jaw_region))]
    for s, tag in ((1, "L"), (-1, "R")):
        centre = V((0.2, s * 0.084, 0.209))
        eye = sphere(f"toad_eye_{tag}", centre, 0.033, 8, 5)
        bind(eye, "Head")
        pieces.append((eye, "smooth", 3, 0.75, toad_eye(centre, s, seed + 20)))
    for leg, (_, attach, knee, end) in front.items():
        s = 1 if leg[1] == "L" else -1
        arm, hand = f"Arm{leg}", f"Hand{leg}"
        wrist = end + V((-0.004, 0, 0.01))
        low = limb_skin(f"toad_arm_{leg}", [V((0.095, s * 0.06, 0.128)), attach.lerp(knee, 0.25), attach.lerp(knee, 0.72), knee.lerp(wrist, 0.12), knee.lerp(wrist, 0.55), wrist],
                        ((0.042, 0.042), (0.041, 0.041), (0.034, 0.034), (0.033, 0.031), (0.027, 0.026), (0.018, 0.02)),
                        ({"Body": 0.6, arm: 0.4}, {arm: 1.0}, {arm: 0.85, hand: 0.15}, {arm: 0.4, hand: 0.6}, {hand: 1.0}, {hand: 1.0}), (0.5, 0, 1),
                        foot=(end + V((0.006, 0, 0)), webbed(end, 0, TOAD_HAND, 0.62, s, 0.024), 0.032, {hand: 1.0}))
        pieces.append((low, "skin", 4, 0.75, toad_hide(seed + 30, toad_leg_region(toe_points(end, 0, TOAD_HAND, s), attach))))
    for leg, (_, attach, knee, end) in hind.items():  # folded beside the body: the thigh forward to the knee, the shin back under it
        s = 1 if leg[1] == "L" else -1
        thigh, shin, foot = f"Thigh{leg}", f"Shin{leg}", f"Foot{leg}"
        out = V((0, s * 0.004, 0))
        at = V((-0.15, s * 0.136, 0))
        low = limb_skin(f"toad_leg_{leg}", [V((-0.165, s * 0.06, 0.122)), attach.lerp(knee, 0.12) + out, attach.lerp(knee, 0.5) + out, attach.lerp(knee, 0.85) + out * 0.6,
                                            knee + V((0.012, s * 0.004, -0.012)), knee.lerp(end, 0.22) + out * 0.7, knee.lerp(end, 0.55) + out * 0.6, end + V((0, 0, -0.008))],
                        ((0.05, 0.05), (0.06, 0.05), (0.058, 0.048), (0.044, 0.04), (0.03, 0.033), (0.034, 0.033), (0.03, 0.028), (0.02, 0.02)),
                        ({"Body": 0.6, thigh: 0.4}, {"Body": 0.15, thigh: 0.85}, {thigh: 1.0}, {thigh: 0.85, shin: 0.15}, {thigh: 0.5, shin: 0.5}, {thigh: 0.1, shin: 0.9}, {shin: 1.0},
                         {shin: 0.6, foot: 0.4}), (0, 0, 1), foot=(at + V((-0.004, 0, 0)), webbed(at, 10, TOAD_FOOT, 0.72, s, 0.03), 0.036, {foot: 1.0}))
        pieces.append((low, "skin", 4, 0.75, toad_hide(seed + 40, toad_leg_region(toe_points(at, 10, TOAD_FOOT, s), attach))))
    return painted(pieces)


# ---------------------------------------------------------------- cave bat

BAT_COLOURS = {"fur": "#6d4a31", "pale": "#a17c55", "dark": "#2a1c16", "skin": "#4a2c25", "membrane": "#5b3329", "vein": "#2b1612", "pink": "#96504a", "tooth": "#e8dfc8"}
BAT_TRUNK = ((0.166, -0.002, 0.011, 0.014, 0.008, 2), (0.152, 0.002, 0.02, 0.022, 0.012, 2), (0.131, 0.009, 0.03, 0.027, 0.02, 2), (0.103, 0.013, 0.039, 0.034, 0.03, 2),
             (0.075, 0.009, 0.046, 0.04, 0.042, 2), (0.046, 0.004, 0.062, 0.05, 0.053, 2), (0.0, 0.0, 0.06, 0.047, 0.052, 2), (-0.045, -0.002, 0.046, 0.037, 0.042, 2),
             (-0.082, -0.006, 0.028, 0.022, 0.025, 2), (-0.104, -0.008, 0.012, 0.01, 0.011, 2))
BAT_JAW = ((0.155, -0.0135, 0.011, 0.003, 0.006, 2), (0.138, -0.0135, 0.019, 0.004, 0.011, 2), (0.112, -0.012, 0.023, 0.006, 0.014, 2))


def fur(seed, colour, depth=0.0045):
    """A dense coat laid back along the body, its tufts in the relief and the paint, over ``colour(co, nr)``: the ground (linear
    RGB) and how bare the skin is (0..1)."""
    def detail(obj, openness):
        co, nr = coords(obj), normals(obj)
        albedo, bare = colour(co, nr)
        coarse, fine = strokes(co, (-1, 0, -0.12), 0.009, 0.04, seed), strokes(co, (-1, 0, -0.12), 0.0045, 0.025, seed + 1)
        displace(obj, depth * (coarse + 0.5 * fine) * (1 - bare))
        albedo = albedo * np.clip(1 + (coarse + 0.5 * fine) * (1 - bare), 0.35, 1.8)[:, None] * baked_light(obj, openness, 0.55, 0.35)
        paint(obj, np.maximum(albedo, 0.003), 0.86 - 0.3 * bare, ao=False, openness=openness)
    return detail


def bat_coat(co, nr):
    """The trunk and face: a dark mantle, a paler ruff and belly, the pink nose-leaf, small eyes and the fangs."""
    c = {k: srgb(v) for k, v in BAT_COLOURS.items()}
    x, y, z, up = co[:, 0], np.abs(co[:, 1]), co[:, 2], nr[:, 2]
    albedo = mix(c["fur"], c["pale"], smoothstep(0.1, -0.6, up) * smoothstep(0.1, 0.04, x))
    albedo = mix(albedo, c["dark"], 0.75 * smoothstep(0.02, 0.05, x) * smoothstep(0.1, 0.075, x) * smoothstep(-0.2, 0.3, up))
    albedo = mix(albedo, c["pale"], 0.55 * smoothstep(0.075, 0.09, x) * smoothstep(0.125, 0.11, x))
    face = smoothstep(0.118, 0.138, x)
    albedo = mix(albedo, c["dark"] * 1.5, face)
    leaf = np.hypot(y / 0.0068, (z - 0.012) / 0.0125)
    albedo = mix(albedo, c["pink"] * 0.7, 0.8 * smoothstep(1.0, 0.75, leaf) * smoothstep(0.146, 0.152, x))
    albedo = mix(albedo, c["dark"], smoothstep(0.0024, 0.0014, np.hypot(y - 0.003, z - 0.007)) * smoothstep(0.15, 0.156, x))
    eye = np.hypot(np.hypot(x - 0.137, y - 0.0275), z - 0.021)
    albedo = mix(albedo, srgb("#060404"), smoothstep(0.0095, 0.0075, eye))
    mouth = smoothstep(-0.35, -0.7, up) * smoothstep(0.112, 0.122, x)
    albedo = mix(albedo, c["pink"] * 0.6, mouth)
    albedo = mix(albedo, c["tooth"], smoothstep(0.0052, 0.0034, np.hypot(x - 0.152, y - 0.0105)) * smoothstep(0.0, -0.4, up))
    return albedo, np.maximum(face * 0.7, np.maximum(mouth, smoothstep(0.013, 0.009, eye)))


def bat_gums(co, nr):
    c = {k: srgb(v) for k, v in BAT_COLOURS.items()}
    albedo = mix(np.tile(c["dark"] * 1.5, (len(co), 1)), c["pink"], smoothstep(0.3, 0.7, nr[:, 2]))
    fang = smoothstep(0.0048, 0.0032, np.hypot(co[:, 0] - 0.148, np.abs(co[:, 1]) - 0.0085)) * smoothstep(0, 0.4, nr[:, 2])
    return mix(albedo, c["tooth"], fang), np.ones(len(co))


def bat_ear(tag, s, seed):
    """A big ear: a cupped leaf with its ribbed pink hollow forward."""
    c = {k: srgb(v) for k, v in BAT_COLOURS.items()}
    skin, held = Skin(), {f"Ear{tag}": 1.0}
    along, root = V((-0.18, s * 0.42, 1)).normalized(), V((0.093, s * 0.026, 0.03))
    wide = V((0.45, s * 0.9, -0.3))
    wide = (wide - along * wide.dot(along)).normalized()
    front = wide.cross(along) * s
    rows = []
    for u, w, cup in ((0.0, 0.015, 0.004), (0.036, 0.025, 0.012), (0.066, 0.017, 0.008)):
        at = root + along * u
        rows.append(skin.ring([at + wide * w, at - front * cup, at - wide * w, at - front * (cup + 0.006)], [held] * 4))
    rows.append(skin.ring([root + along * 0.092 + wide * 0.004], [held]))
    skin.strip(rows, 3)
    middle, up, across, facing = (np.array(v) for v in (root + along * 0.04, along, wide, front))

    def colour(co, nr):
        inner = smoothstep(0.1, 0.5, nr @ facing)
        hollow = smoothstep(1.0, 0.5, np.hypot((co - middle) @ across / 0.022, (co - middle) @ up / 0.05))
        albedo = mix(np.tile(c["skin"], (len(co), 1)), c["pink"], inner * hollow)
        return mix(albedo, c["dark"], 0.5 * inner * smoothstep(0.5, 0.9, np.sin(((co - middle) @ up) * 420))), 0.4 + 0.6 * inner
    return skin.object(f"bat_ear_{tag}"), "smooth", 3, 0.0, fur(seed, colour, 0.003)


def bat_sheet(name, grids, s):
    """The membranes of one side as one sheet: ``grids`` of (position, weights) whose shared borders are welded, unwrapped flat
    as the wing lies spread at rest."""
    skin, found = Skin(), {}

    def corner(p, held):
        key = tuple(round(c, 4) for c in p)
        if key not in found:
            found[key] = skin.ring([p], [held])[0]
        return found[key]

    skin.chart += 1
    for grid in grids:
        rows = [[corner(p, held) for p, held in row] for row in grid]
        for r0, r1 in zip(rows, rows[1:]):
            for k in range(len(r0) - 1):
                quad = list(dict.fromkeys((r0[k], r1[k], r1[k + 1], r0[k + 1])))
                if len(quad) > 2:
                    skin.face(quad, [(10 * skin.chart + s * v.co.y, v.co.x) for v in quad])
    skin.bm.normal_update()
    for face in skin.bm.faces:
        if face.normal.z < 0:
            face.normal_flip()
    return skin.object(name, outward=False)


def bat_leather(seed, fingers, arm):
    """A wing's skin: the ``fingers`` raised and dark in it, elastin wrinkles fanning between them, a net of veins, thin and
    warm in the middle of each panel and dark along the ``arm``."""
    c = {k: srgb(v) for k, v in BAT_COLOURS.items()}

    def detail(obj, openness):
        co = coords(obj)
        away, limb = (np.min([seg_distance(co, a, b) for a, b in lines], axis=0) for lines in (fingers, arm))
        ridge = smoothstep(0.009, 0.001, away)
        wrist = np.array(arm[-1][1])
        fan = np.arctan2(co[:, 0] - wrist[0], np.abs(co[:, 1]) - abs(wrist[1]))
        wrinkle = np.sin(fan * 42 + 5 * fractal(co, 9.0, 2, seed)) * smoothstep(0.03, 0.12, np.linalg.norm(co - wrist, axis=1))
        f1, f2 = cells(co, 27.0, seed + 1)
        vein = smoothstep(0.1, 0.02, f2 - f1) * smoothstep(0.01, 0.025, away)
        displace(obj, 0.0045 * ridge + 0.0012 * wrinkle + 0.0012 * vein)
        thin = smoothstep(0.012, 0.075, np.minimum(away, limb))
        albedo = mix(c["skin"], c["membrane"] * 1.35, thin * np.clip(0.75 + 0.6 * fractal(co, 6.0, 2, seed + 2), 0, 1))
        albedo = albedo * (1 + 0.14 * wrinkle)[:, None]
        albedo = mix(albedo, c["vein"], 0.34 * vein)
        albedo = mix(albedo, c["dark"], np.maximum(0.85 * ridge, 0.6 * smoothstep(0.035, 0.012, limb)))
        albedo = mix(albedo, c["dark"], 0.45 * smoothstep(0.2, 0.4, fractal(co, 24.0, 2, seed + 3)))
        albedo = mix(albedo, c["fur"], 0.7 * smoothstep(0.1, 0.045, np.abs(co[:, 1])))
        paint(obj, np.maximum(albedo, 0.003), 0.62 + 0.1 * thin, ao=False, openness=openness)
    return detail


def bat_parts(wing, hip, ankle, tail, sheets, seed):
    """``wing``: the left wing's joints and digit tips at rest; ``sheets``: side -> its membranes' grids of (position, weights)."""
    c = {k: srgb(v) for k, v in BAT_COLOURS.items()}
    pieces = [(barrel("bat_trunk", BAT_TRUNK, 10, handover("Head", "Body", 0.055, 0.095), tips=(0.004, 0.006)), "smooth", 4, 0.75, fur(seed, bat_coat)),
              (barrel("bat_jaw", BAT_JAW, 6, handover("Jaw", "Head", 0.108, 0.125), tips=(0.004, 0.004)), "smooth", 3, 0.6, fur(seed + 5, bat_gums))]
    for s, tag in ((1, "L"), (-1, "R")):
        side = lambda p: V((p.x, s * p.y, p.z))
        pieces.append(bat_ear(tag, s, seed + 6))
        shoulder, elbow, wrist = (side(wing[k]) for k in ("shoulder", "elbow", "wrist"))
        arm, fore, leg = f"Arm{tag}", f"Fore{tag}", f"Leg{tag}"
        low = limb_skin(f"bat_arm_{tag}", [V((0.03, s * 0.02, 0.005)), shoulder.lerp(elbow, 0.12), shoulder.lerp(elbow, 0.6), elbow, elbow.lerp(wrist, 0.4), wrist, wrist + V((0.03, -s * 0.004, 0.006))],
                        ((0.024, 0.026), (0.021, 0.026), (0.012, 0.014), (0.0125, 0.013), (0.0085, 0.0095), (0.009, 0.0095), (0.002, 0.002)),
                        ({"Body": 0.7, arm: 0.3}, {"Body": 0.25, arm: 0.75}, {arm: 1.0}, {arm: 0.5, fore: 0.5}, {fore: 1.0}, {fore: 1.0}, {fore: 1.0}), (0, 0, 1), around=5)
        sleeve = lambda co, nr: (mix(np.tile(c["dark"] * 1.4, (len(co), 1)), c["fur"], smoothstep(0.17, 0.08, np.abs(co[:, 1]))), smoothstep(0.1, 0.18, np.abs(co[:, 1])))
        pieces.append((low, "leather", 3, 0.75, fur(seed + 7, sleeve)))
        lay = lambda p: np.array(side(p))
        fingers = [*((lay(wing["wrist"]), lay(wing[digit])) for digit in ("Dig3", "Dig4", "Dig5")), (lay(hip), lay(ankle)), (np.array(tail[0]), np.array(tail[1]))]
        limbs = [(lay(wing["shoulder"]), lay(wing["elbow"])), (lay(wing["elbow"]), lay(wing["wrist"]))]
        pieces.append((bat_sheet(f"bat_wing_{tag}", sheets[tag], s), "leather", 4, 0.0, bat_leather(seed + 10, fingers, limbs)))
        a, b = side(hip), side(ankle)
        along = (b - a).normalized()
        low = limb_skin(f"bat_leg_{tag}", [a - along * 0.012, a.lerp(b, 0.35), b, b + along * 0.009 + V((0, 0, -0.004)), b + along * 0.03 + V((0, 0, -0.012))],
                        ((0.018, 0.02), (0.011, 0.012), (0.0065, 0.0065), (0.005, 0.0125), (0.0015, 0.0125)), ({"Body": 0.5, leg: 0.5}, *({leg: 1.0},) * 4), (0, 0, 1), around=4)

        def toes(co, nr, b=np.array(b)):
            away = np.linalg.norm(co - b, axis=1)
            albedo = mix(np.tile(c["fur"], (len(co), 1)), c["dark"], smoothstep(0.045, 0.02, away))
            claws = smoothstep(0.022, 0.029, away) * smoothstep(0.2, 0.7, np.cos((co[:, 1] - b[1]) * 1250)) * smoothstep(b[0], b[0] - 0.01, co[:, 0])
            return mix(albedo, c["tooth"] * 0.5, 0.6 * claws), smoothstep(0.05, 0.03, away)
        pieces.append((low, "leather", 3, 0.6, fur(seed + 8, toes)))
    return painted(pieces)


# ---------------------------------------------------------------- marsh adder

ADDER_COLOURS = {"ground": "#8b8560", "pale": "#b9b184", "zig": "#1c1812", "belly": "#3b3a34", "mouth": "#c98a86", "fang": "#efe9d6", "eye": "#c03a1a"}
ADDER_ZIGZAG = 0.088  # metres from one point of the zigzag to the next on the same side
# The head, from the snout back to where the body takes over: metres ahead of the neck joint and above it, half width, up, down.
ADDER_HEAD = ((0.098, 0.0, 0.0095, 0.006, 0.003), (0.086, 0.002, 0.0185, 0.0125, 0.005), (0.063, 0.004, 0.026, 0.0175, 0.007), (0.038, 0.005, 0.0365, 0.02, 0.008),
              (0.014, 0.003, 0.0375, 0.0185, 0.011), (-0.012, 0.0, 0.0265, 0.0175, 0.0165))
ADDER_JAW = ((0.09, -0.0045, 0.011, 0.002, 0.004), (0.074, -0.005, 0.021, 0.002, 0.007), (0.042, -0.0055, 0.032, 0.002, 0.0095), (0.008, -0.006, 0.03, 0.004, 0.0095))
ADDER_RINGS = 29  # along the body: two to a bone, so a coil stays round


def adder_scales(neck, height, seed, jaw=False):
    """Keeled scales in staggered rows in the relief and the paint; the dark zigzag down the back, a spot in each bay of it on
    the flank, the crown's V, the eye stripe and the dark belly. ``neck``: the neck joint; ``height(s)`` how high the body's
    axis lies ``s`` metres behind it."""
    c = {k: srgb(v) for k, v in ADDER_COLOURS.items()}

    def detail(obj, openness):
        co, nr = coords(obj), normals(obj)
        s = neck.x - co[:, 0]
        a = np.arctan2(co[:, 1], co[:, 2] - height(s))  # 0 along the back, pi under the belly
        head = smoothstep(0.012, -0.004, s)
        # scales about 1.5 cm long, flatter on the head
        row = np.round(a / (2 * math.pi) * 20)
        along = s / 0.0155 + 0.5 * (row % 2)
        u, v = along - np.floor(along) - 0.5, a / (2 * math.pi) * 20 - row
        rim = smoothstep(0.3, 0.52, np.hypot(u, 0.95 * v))
        keel = smoothstep(0.16, 0.02, np.abs(v)) * (1 - rim) * (1 - head)
        under = smoothstep(2.0, 2.35, np.abs(a))
        plates = smoothstep(0.35, 0.48, np.abs(s / 0.017 - np.round(s / 0.017)))  # the belly's broad plates
        displace(obj, (0.0016 * (1 - rim) * (1 - 0.55 * head) + 0.0009 * keel) * (1 - under) + 0.0012 * (1 - plates) * under)
        tint = np.sin(row * 12.9 + np.floor(along) * 78.2) * 0.5
        albedo = mix(c["ground"], c["pale"], smoothstep(-0.2, 0.35, fractal(co, 9.0, 2, seed) + 0.35 * tint))
        body = smoothstep(0.02, 0.035, s)
        edge = np.abs(a - 0.62 * (1 - 4 * np.abs((s / ADDER_ZIGZAG) % 1.0 - 0.5)))
        albedo = mix(albedo, c["pale"] * 1.12, 0.75 * body * smoothstep(0.72, 0.6, edge))
        albedo = mix(albedo, c["zig"], body * smoothstep(0.5, 0.42, edge))
        spot = np.hypot(((s / ADDER_ZIGZAG + np.where(a > 0, 0.5, 0.0) + 0.25) % 1.0 - 0.5) * 3.1, (np.abs(a) - 1.62) / 0.36)
        albedo = mix(albedo, c["zig"], 0.85 * body * smoothstep(1.0, 0.8, spot) * smoothstep(1.24, 1.15, s))
        albedo = mix(albedo, c["belly"], 0.92 * under * (1 - head))
        x, y, z = -s, np.abs(co[:, 1]), co[:, 2] - neck.z
        eye = np.full(len(co), 1.0) if jaw else np.hypot(np.hypot(x - 0.058, (y - 0.0235) * 0.6), z - 0.0135)
        if not jaw:
            crown = np.maximum(smoothstep(0.0065, 0.004, np.abs(y - 0.021 + 0.62 * (x + 0.004))) * smoothstep(0.034, 0.028, x) * smoothstep(-0.02, -0.01, x),
                               smoothstep(0.007, 0.004, y) * smoothstep(-0.004, -0.012, x) * smoothstep(-0.04, -0.03, x))
            albedo = mix(albedo, c["zig"], 0.95 * crown * smoothstep(0.35, 0.6, nr[:, 2]))
            stripe = smoothstep(0.0075, 0.0045, np.abs(z - 0.0055 - 0.05 * (x - 0.05))) * smoothstep(-0.035, -0.02, x) * smoothstep(0.075, 0.066, x)
            albedo = mix(albedo, c["zig"], 0.95 * stripe * smoothstep(0.75, 0.4, np.abs(nr[:, 2])))
            albedo = mix(albedo, c["pale"] * 1.15, 0.7 * smoothstep(0.004, 0.0, z) * head * smoothstep(-0.6, -0.2, nr[:, 2]))  # the lips
            albedo = mix(albedo, c["zig"], smoothstep(0.0095, 0.008, eye))
            albedo = mix(albedo, c["eye"], smoothstep(0.0072, 0.006, eye))
            albedo = mix(albedo, srgb("#060403"), smoothstep(0.0018, 0.001, np.abs(x - 0.058)) * smoothstep(0.0066, 0.0055, eye))
            brow = smoothstep(0.012, 0.007, np.abs(z - 0.021)) * smoothstep(0.017, 0.022, y) * smoothstep(0.04, 0.05, x) * smoothstep(0.075, 0.068, x)
            displace(obj, 0.0028 * smoothstep(0.0095, 0.004, eye) + 0.002 * brow)
        inside = smoothstep(0.35, 0.7, nr[:, 2] * (1 if jaw else -1)) * smoothstep(0.0, 0.012, x)
        albedo = mix(albedo, c["mouth"], inside)
        fang = np.hypot((x - 0.066) / 0.013, (y - 0.0125) / (0.002 if jaw else 0.0042))
        albedo = mix(albedo, c["fang"], inside * smoothstep(1.0, 0.7, fang))
        if jaw:
            albedo = mix(albedo, c["belly"] * 2.2, (1 - inside) * 0.8)
        albedo = albedo * (1 - 0.45 * rim * (1 - inside) * (1 - 0.5 * under))[:, None] * baked_light(obj, openness, 0.45, 0.3)
        paint(obj, np.maximum(albedo, 0.003), 0.5 + 0.12 * rim - 0.15 * inside - 0.3 * smoothstep(0.0095, 0.006, eye), ao=False, openness=openness)
    return detail


def adder_parts(rest, radius, flat, seed):
    """``rest``: the spine's joints, neck first; ``radius(s)`` the body's at ``s`` metres behind the neck, ``flat`` its height over its width."""
    neck, bones = rest[0], len(rest) - 1
    bone = (rest[0].x - rest[-1].x) / bones
    head = lambda rows: [(neck.x + x, neck.z + z, w, up, down, 2.2) for x, z, w, up, down in rows]
    stations, start = head(ADDER_HEAD), -ADDER_HEAD[-1][0]
    for k in range(1, ADDER_RINGS + 1):
        s = start + (bone * bones - start) * k / ADDER_RINGS
        stations.append((neck.x - s, flat * radius(s), radius(s), flat * radius(s), flat * radius(s), 2))

    def spine(p, _):
        """Each vertex between the two bones whose middles it lies between, and the head from the neck joint on."""
        s = neck.x - p.x
        at = min(max(s / bone - 0.5, 0.0), bones - 1.0)
        i = min(int(at), bones - 2)
        ahead = float(smoothstep(0.02, -0.012, s))
        return {"Head": ahead, f"Spine{i + 1}": (1 - ahead) * (1 - at + i), f"Spine{i + 2}": (1 - ahead) * (at - i)}

    ways = np.linspace(0, bone * bones, 120)
    height = lambda s: np.interp(s, ways, [flat * radius(w) for w in ways])
    first = len(ADDER_HEAD)
    pieces = [(barrel("adder_body", stations, 8, spine, tips=(0.004, 0.02), cuts=[first + 6 * k for k in range(5)]), "smooth", 5, 0.75, adder_scales(neck, height, seed)),
              (barrel("adder_jaw", head(ADDER_JAW), 6, handover("Jaw", "Head", neck.x, neck.x + 0.03), tips=(0.003, 0.02)), "smooth", 4, 0.6,
               adder_scales(neck, lambda s: neck.z, seed + 5, jaw=True))]
    # the tongue is a forked ribbon: it shows only where it flicks out past the snout
    skin, held = Skin(), {"Tongue": 1.0}
    skin.chart += 1
    at = lambda x, y: neck + V((x, y, -0.0035))
    root, fork = (skin.ring([at(x, -w), at(x, w)], [held] * 2) for x, w in ((0.03, 0.0032), (0.066, 0.0026)))
    right, notch, left = skin.ring([at(0.087, -0.0095), at(0.072, 0.0), at(0.087, 0.0095)], [held] * 3)
    for corners in ((root[0], fork[0], fork[1], root[1]), (fork[0], right, notch), (fork[1], notch, left), (fork[0], notch, fork[1])):
        skin.face(corners, [(10 * skin.chart + v.co.x, v.co.y) for v in corners])
    pieces.append((skin.object("adder_tongue", outward=False), "smooth", 2, 0.0,
                   lambda obj, openness: paint(obj, np.tile(srgb("#2a0d10"), (len(obj.data.vertices), 1)), 0.4, ao=False)))
    return painted(pieces)


BODIES = {"bog-toad": toad_parts, "cave-bat": bat_parts, "marsh-adder": adder_parts}


def body(animal, obj, *arguments):
    """Build ``animal``'s parts round its rig's joints (``arguments``) and bake them into ``obj``'s mesh."""
    noise.seed_set(SEEDS[animal])
    return assemble(BODIES[animal](*arguments, SEEDS[animal]), f"greyhaven.wild.{animal}", obj, margin=0.012, occlusion=True)
