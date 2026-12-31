"""Greyhaven waterside masonry (kits/greyhaven-masonry.md): a modular dry-stone kit for a narrow brook through the Outpost.

Built for the owner's brook reference (docs/greyhaven-masonry/brook-style.png, asset-tooling#915, mmorpg#1598): a narrow
channel between battered dry-stone retaining walls with flat coping to walk on, steps down to the water, timber-framed
houses on stone foundations, a footbridge on coursed abutments and riffles and small cascades over boulders.

Families, every piece one mesh on one procedural atlas (``MATERIAL``):

- **channel walls** ``wall-2m``, ``wall-1m``, ``curve-outer`` (a concave 45 degree bend), ``curve-inner`` (its convex
  partner), ``corner-outer`` and ``corner-inner`` (90 degree corners), each ``-h10``, ``-h15`` or ``-h20`` (1.0, 1.5 or
  2.0 m from the walkable coping down to the bed), and ``cap-2m`` and ``cap-1m``, the coping course on its own;
- **steps** ``steps-h10/15/20``, a flight set into the bank between two cheek walls, and ``landing``, the platform at its
  foot by the water;
- **foundations** ``foundation-8x6``, ``-6x7`` and ``-8x7`` under the Outpost house, smithy and farmhouse footprints
  (docs/outpost-kit.md), and ``plinth-2m``, ``plinth-1m`` and ``plinth-corner`` for any other footprint on the 1 m grid;
- **abutments** ``abutment-h10/15/20`` for the settlement props' 9 m footbridge (docs/settlement-props.md);
- **bed stones** ``boulder-1..3``, ``riffle-2m``, ``riffle-3m``, ``cascade-2m`` and ``cascade-3m``.

Frame: metres, glTF axes (+Y up), right-handed. A wall's origin is on its walkable top (``y = 0``, the bank) at the middle
of its water face line, the water towards +Z; its face leans back by ``BATTER`` and its foot runs ``BURY`` below the
bed. Foundations and plinths put ``y = 0`` at the house's ground line and the house's outer wall face on the origin.
Bed stones stand on the bed at ``y = 0``. Snap nodes (``socket.snap.*``) sit on a piece's open ends at the top of its
face line, turned (yaw about +Y) to the face's normal: two pieces join where their nodes meet with the same yaw.
Attach nodes (``socket.attach.*``) mark where other things go: the landing, the footbridge's deck, the house.

``arguments`` are ``piece`` and ``level`` (0 is full detail, 1 and 2 are ``lod1`` and ``lod2`` in the same frame and on
the same atlas; ``"source"`` is full detail on a grid fine enough to hold every joint of the atlas's relief, the detailed
source a high-to-low piece is simplified and baked from, kits/greyhaven-masonry.md#high-to-low). Variation is a SHA-256 of fixed keys (``rnd``), the same at every level; the textures come from numpy's
legacy ``RandomState``, through the declared input ``common`` (``kit_common.py``).

``build(piece, collection, level, location, yaw)`` also works in a live Blender after ``use_common(runpy.run_path(...))``.
"""
import math

import bmesh
import bpy
import numpy as np

RECIPE = "greyhaven-masonry-v1"
MATERIAL = "greyhaven-masonry"

# ---------------------------------------------------------------- dimensions (metres)
HEIGHTS = {"h10": 1.0, "h15": 1.5, "h20": 2.0}  # from the coping's top down to the bed
GRID = 0.5            # horizontal snap grid; every length below is a multiple of it, except the curves' chords
RISE = 0.25           # vertical grid: heights, step risers
TREAD = 0.32
WALL_T = 0.6          # wall thickness at the top, coping included
BATTER = 0.05         # how far the face leans back per metre of height
CAP_H = 0.16          # coping course height
CAP_OVER = 0.05       # how far the coping overhangs the face
BURY = 0.3            # how far a footing runs below the bed or ground
CURVE_ANGLE = 45.0
CURVE_OUTER_R = 6.0   # concave face radius: the outer bank of a bend
CURVE_INNER_R = 3.0   # convex face radius: the inner bank, concentric with the outer, so the bend keeps a 3 m channel
LEG = 1.0             # corner legs
STAIR_W = 1.2         # clear width of a flight; its cheek walls make it a 2 m module
PIER_W = 3.0          # abutment width: the 2.2 m footbridge with 0.4 m to spare each side
PIER_PROJ = 0.4       # how far an abutment stands proud of the wall face
SEAT_BACK = 2.1       # how far an abutment's paved seat reaches back into the bank
FOUND_DEPTH = 2.0     # foundation and plinth depth below the house's ground line
FOUND_OUT = 0.08      # how far a foundation face stands proud of the house's outer wall face
QUOIN_H = 0.28
QUOIN_PROUD = 0.02
DISPLACE = 0.05       # relief of the wall faces' stones, peak to peak
FOOTPRINTS = {"8x6": (8.0, 6.0), "6x7": (6.0, 7.0), "8x7": (8.0, 7.0)}  # Outpost house, smithy, farmhouse
BRIDGE = {"width": 2.2, "deck": 6.6, "length": 9.0}  # settlement.props.footbridge

# Face grid spacing (metres) at levels 0, 1 and 2: dry-stone faces carry their stones' relief, dressed faces less of it.
FACE_STEP = {"rubble": (0.15, 0.3, 0.6), "coursed": (0.25, 0.5, 1.0)}
# Icosphere subdivisions (bmesh counts the bare icosahedron as 1) at levels 0, 1 and 2, by kind of stone.
STONE_SUBDIV = {"boulder": (4, 3, 2), "sill": (3, 2, 1), "pebble": (2, 1, 1)}
# The detailed source (level "source"): full detail's shape on a grid of about the atlas relief's own joints.
SOURCE_STEP = {"rubble": 0.02, "coursed": 0.025}
SOURCE_SUBDIV = {"boulder": 6, "sill": 5, "pebble": 4}

# ---------------------------------------------------------------- atlas
ATLAS_EDGE = 2048
GUTTER = 8
CELLS = {
    "rubble": (8, 8, 1008, 1264),      # dry-stone face, 2 m wide (tiles along u) and 2.5 m tall, top at the coping
    "coursed": (1032, 8, 1008, 1264),  # dressed coursed face for foundations and abutments, same size
    "stone": (8, 1288, 496, 496),      # 1 m of plain stone: coping and quoin sides
    "slab": (520, 1288, 496, 496),     # 1 m of dressed top: treads, coping and seat tops
    "boulder": (1032, 1288, 496, 496), # 1 m of water-worn stone
    "lichen": (1544, 1288, 496, 496),  # 1 m of stone with lichen and moss, for foundation tops and old copings
}
CELL_METRES = {"rubble": (2.0, 2.5), "coursed": (2.0, 2.5), "stone": (1.0, 1.0), "slab": (1.0, 1.0), "boulder": (1.0, 1.0), "lichen": (1.0, 1.0)}

# sRGB colours. ROCK is Greyhaven's rock palette (cliff_outcrop.py PALETTE["rock"], 0x8b877e); MOSS its moss (0x667447).
ROCK = np.array((0.545, 0.529, 0.494)) * 0.86
DRESSED = np.array((0.60, 0.585, 0.545)) * 0.92
BOULDER = np.array((0.5, 0.48, 0.44))
EARTH = np.array((0.16, 0.14, 0.11))
MOSS = np.array((0.40, 0.455, 0.278))
LICHEN = np.array((0.74, 0.73, 0.64))
# Vertex tints (sRGB multipliers, COLOR_0): damp feet, mossy tops, wet stones below the waterline.
DAMP = (0.56, 0.6, 0.5)
MOSS_TINT = (0.52, 0.66, 0.32)
WET = (0.5, 0.52, 0.46)
WATERLINE = 0.18      # metres above the bed below which stones read wet
DAMP_RISE = 0.6       # metres above the bed the damp stain climbs a wall

MASONRY = {
    # Dry stone: uneven courses of rounded, irregular stones, each short of its course's height by up to a third, so
    # dark voids and moss open between them.
    "rubble": dict(seed=9101, course=(0.12, 0.34), ratio=(1.3, 3.0), joint=0.009, warp=0.04, round=0.04, fill=0.72,
                   tilt=0.14, bulge=0.06, base=ROCK, tone=0.36, moss=0.5, mortar=np.array((0.07, 0.065, 0.055))),
    # Dressed: level courses of squared blocks in thin joints.
    "coursed": dict(seed=9201, course=(0.22, 0.3), ratio=(1.8, 3.2), joint=0.007, warp=0.008, round=0.018, fill=0.96,
                    tilt=0.0, bulge=0.035, base=DRESSED, tone=0.18, moss=0.25, mortar=np.array((0.22, 0.2, 0.17))),
}

C = {}
ATLAS = {}  # painted once per Blender session: the face relief maps the wall builders displace by


def use_common(namespace):
    """Bind the shared helpers from ``kit_common.py``."""
    C.clear()
    C.update({name: namespace[name] for name in namespace["NAMES"]})


def rnd(*keys):
    return C["rnd"]("greyhaven-masonry", *keys)


def between(lo, hi, *keys):
    return lo + (hi - lo) * rnd(*keys)


def smoothstep(lo, hi, x):
    t = np.clip((x - lo) / (hi - lo), 0, 1)
    return t * t * (3 - 2 * t)


def srgb_to_linear(c):
    return tuple(C["srgb_to_linear"](v) for v in c)


def lerp3(a, b, t):
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(3))


# ---------------------------------------------------------------- atlas painting (numpy, tileable along u)

def rnoise(w, h, cx, cy, seed):
    """Smooth value noise over a ``w`` x ``h`` image with ``cx`` x ``cy`` cells; it tiles along both axes."""
    grid = np.random.RandomState(seed).rand(cy, cx)
    def axis(n, c):
        t = (np.arange(n) + 0.5) * c / n
        i0 = np.floor(t).astype(int)
        f = t - i0
        return i0 % c, (i0 + 1) % c, f * f * (3 - 2 * f)
    x0, x1, fx = axis(w, cx)
    y0, y1, fy = axis(h, cy)
    a = grid[np.ix_(y0, x0)] * (1 - fx) + grid[np.ix_(y0, x1)] * fx
    b = grid[np.ix_(y1, x0)] * (1 - fx) + grid[np.ix_(y1, x1)] * fx
    return a * (1 - fy)[:, None] + b * fy[:, None]


def rfbm(w, h, cx, cy, octaves, seed):
    total, weight, amp = np.zeros((h, w)), 0.0, 1.0
    for o in range(octaves):
        total += amp * rnoise(w, h, max(int(cx * 2**o), 1), max(int(cy * 2**o), 1), seed + o)
        weight += amp
        amp *= 0.5
    return total / weight


def mix(a, b, t):
    return a * (1 - t[..., None]) + b * t[..., None]


def masonry(name, w, h):
    """A face of stones in courses, ``w`` x ``h`` pixels over the cell's metres; tiles along u. Returns colour, height,
    roughness and the relief the wall builders displace their faces by (metres of protrusion, blurred)."""
    spec = MASONRY[name]
    wm, hm = CELL_METRES[name]
    seed = spec["seed"]
    state = np.random.RandomState(seed)
    xs = (np.arange(w) + 0.5) / w * wm
    ys = (np.arange(h) + 0.5) / h * hm
    wx = rfbm(w, h, int(5 * wm), int(5 * hm), 3, seed + 1) - 0.5
    wy = rfbm(w, h, int(5 * wm), int(5 * hm), 3, seed + 2) - 0.5
    U = (xs[None, :] + wx * spec["warp"]) % wm
    V = ys[:, None] + wy * spec["warp"]
    tops = [-0.06]
    while tops[-1] < hm + 0.3:
        tops.append(tops[-1] + state.uniform(*spec["course"]))
    tops = np.array(tops)
    course = np.clip(np.searchsorted(tops, V, side="right") - 1, 0, len(tops) - 2)
    edge = np.full((h, w), -1.0)
    value = np.zeros((h, w))
    hue = np.zeros((h, w))
    proud = np.zeros((h, w))
    below_top = np.ones((h, w))
    for c in range(len(tops) - 1):
        mask = course == c
        t0, t1 = tops[c], tops[c + 1]
        ch = t1 - t0
        cuts = [0.0]
        while cuts[-1] < wm:
            cuts.append(cuts[-1] + ch * state.uniform(*spec["ratio"]))
        cuts = np.array(cuts) * (wm / cuts[-1])
        n = len(cuts) - 1
        offset = state.uniform(0, wm)
        vals, hues, prouds = state.rand(n), state.rand(n), state.rand(n)
        fills = state.uniform(spec["fill"], 1.0, n)
        tilts = state.uniform(-1, 1, n) * spec["tilt"]
        rounds = state.uniform(0.5, 1.4, n) * spec["round"]
        # Chinking: small flat stones packed into the gaps under the short stones.
        chinks = [0.0]
        while chinks[-1] < wm:
            chinks.append(chinks[-1] + state.uniform(0.05, 0.15))
        chinks = np.array(chinks) * (wm / chinks[-1])
        chink_vals = state.rand(len(chinks) - 1)
        if not mask.any():
            continue
        uu = (U[mask] - offset) % wm
        vv = V[mask]
        k = np.clip(np.searchsorted(cuts, uu, side="right") - 1, 0, n - 1)
        mid = (cuts[k] + cuts[k + 1]) / 2
        top = t0 + tilts[k] * (uu - mid) * 0.3
        bottom = t0 + ch * fills[k]
        dx = np.minimum(uu - cuts[k], cuts[k + 1] - uu)
        dy = np.minimum(vv - top, bottom - vv)
        r = rounds[k]
        e = r - np.hypot(np.maximum(r - dx, 0), np.maximum(r - dy, 0))
        e = np.where((dx < 0) | (dy < 0), np.minimum(dx, dy), e)
        val = vals[k]
        gap = t1 - bottom
        kc = np.clip(np.searchsorted(chinks, uu, side="right") - 1, 0, len(chinks) - 2)
        cdx = np.minimum(uu - chinks[kc], chinks[kc + 1] - uu)
        cdy = np.minimum(vv - bottom - 0.006, t1 - vv)
        cr = 0.012
        ce = cr - np.hypot(np.maximum(cr - cdx, 0), np.maximum(cr - cdy, 0))
        ce = np.where((cdx < 0) | (cdy < 0), np.minimum(cdx, cdy), ce)
        in_gap = (vv > bottom) & (gap > 0.035)
        e = np.where(in_gap, ce, e)
        val = np.where(in_gap, chink_vals[kc] * 0.7, val)
        edge[mask], value[mask], hue[mask], proud[mask] = e, val, hues[k], np.where(in_gap, 0.2, prouds[k])
        below_top[mask] = np.where(in_gap, vv - bottom, vv - top)
    joint = spec["joint"]
    stone = smoothstep(joint, joint + 0.005, edge)
    bulge = np.clip((edge - joint) / spec["bulge"], 0, 1) ** 0.5
    mottle = rfbm(w, h, int(6 * wm), int(6 * hm), 3, seed + 4)
    grain = rfbm(w, h, int(30 * wm), int(30 * hm), 3, seed + 5)
    fine = rfbm(w, h, int(90 * wm), int(90 * hm), 2, seed + 6)
    patch = rfbm(w, h, int(3 * wm), int(3 * hm), 4, seed + 7)
    speck = rfbm(w, h, int(50 * wm), int(50 * hm), 2, seed + 8)
    tone = 1 - spec["tone"] / 2 + spec["tone"] * value
    warm = (hue - 0.5)[..., None] * np.array((0.07, 0.03, -0.03))
    stone_colour = (spec["base"] * tone[..., None] + warm) * (0.86 + 0.28 * mottle)[..., None]
    stone_colour *= (0.95 + 0.1 * grain)[..., None] * (0.97 + 0.06 * fine)[..., None]
    stone_colour *= (0.62 + 0.38 * smoothstep(0, 0.7, bulge))[..., None]  # rounded edges turn from the light and gather grime
    lichen = smoothstep(0.7, 0.74, speck) * smoothstep(0.45, 0.7, patch)
    stone_colour = mix(stone_colour, LICHEN * 0.85 * (0.9 + 0.2 * fine)[..., None], lichen * 0.35)
    mortar = spec["mortar"] * (0.75 + 0.5 * grain)[..., None]
    moss_amount = spec["moss"]
    # Moss grows in the joints where it is damp and shaded, in patches, and only creeps a little onto the stones.
    moss_joint = smoothstep(joint + 0.012, joint - 0.004, edge) * smoothstep(0.52, 0.68, patch)
    moss = np.clip(moss_joint * (0.6 + 0.4 * fine), 0, 1) * min(moss_amount * 1.6, 1.0)
    colour = mix(mortar, stone_colour, stone)
    colour = mix(colour, MOSS * 0.7 * (0.7 + 0.5 * fine)[..., None], moss)
    height = stone * (0.35 + 0.55 * bulge + 0.1 * proud) + 0.05 * mottle + 0.06 * grain + 0.03 * fine
    height += moss * 0.25 * fine
    rough = 0.9 - 0.06 * stone * bulge + 0.05 * moss
    relief = np.where(stone > 0.5, (proud - 0.5) * 0.6 + bulge * 0.4, -0.5)
    k = max(int(w / wm * 0.05), 1)  # blur over 5 cm so the faces' relief follows stones, not pixels
    for axis in (0, 1):
        relief = sum(np.roll(relief, s, axis) for s in range(-k, k + 1)) / (2 * k + 1)
    return np.clip(colour, 0, 1), height, rough, relief


def surface(name, w, h):
    """A plain 1 m stone surface that tiles both ways: ``stone``, ``slab`` (dressed, with faint tooling), ``boulder``
    (water-worn) or ``lichen``."""
    seed = {"stone": 9301, "slab": 9401, "boulder": 9501, "lichen": 9601}[name]
    grain = rfbm(w, h, 24, 24, 4, seed)
    fine = rfbm(w, h, 96, 96, 2, seed + 1)
    patch = rfbm(w, h, 3, 3, 4, seed + 2)
    speck = rfbm(w, h, 64, 64, 2, seed + 3)
    if name == "boulder":
        base = BOULDER * (0.9 + 0.12 * grain)[..., None] * (0.96 + 0.08 * fine)[..., None]
        vein = smoothstep(0.035, 0.0, np.abs(rfbm(w, h, 3, 2, 3, seed + 4) - 0.5)) * smoothstep(0.45, 0.6, patch)
        colour = mix(base, np.array((0.78, 0.77, 0.72)), vein * 0.6)
        height = 0.6 * grain + 0.1 * fine
        return colour, height, 0.84 + 0.08 * grain, 2.0
    base = (DRESSED if name == "slab" else ROCK) * (0.86 + 0.22 * grain)[..., None] * (0.93 + 0.14 * fine)[..., None]
    colour = mix(base, LICHEN * (0.9 + 0.2 * fine)[..., None], smoothstep(0.67, 0.71, speck) * 0.5)
    height = 0.5 * grain + 0.25 * fine
    if name == "slab":
        tooling = np.abs(np.sin((np.arange(w)[None, :] / w) * math.pi * 38 + rfbm(w, h, 4, 4, 2, seed + 5) * 6))
        height = height + 0.12 * tooling
        colour *= (0.97 + 0.03 * tooling)[..., None]
    if name == "lichen":
        moss = smoothstep(0.5, 0.64, patch)
        colour = mix(colour, MOSS * (0.75 + 0.5 * fine)[..., None], moss)
        height = height + moss * 0.25 * fine
    return colour, height, 0.86 + 0.06 * grain, 4.0


def paint_atlas():
    edge = ATLAS_EDGE
    colour, normal, orm = np.zeros((edge, edge, 3)), np.zeros((edge, edge, 3)), np.ones((edge, edge, 3))
    normal[..., 2] = 1
    normal = normal * 0.5 + 0.5
    orm[..., 2] = 0  # no metal
    for name, (x, y, w, h) in CELLS.items():
        if name in MASONRY:
            cell_colour, height, rough, relief = masonry(name, w, h)
            ATLAS[name] = relief
            strength = 22.0
        else:
            cell_colour, height, rough, strength = surface(name, w, h)
        cell_normal = C["normal_map"](height, strength)
        cell_orm = np.ones((h, w, 3))
        cell_orm[..., 1] = rough
        cell_orm[..., 2] = 0
        for target, pixels in ((colour, cell_colour), (normal, cell_normal), (orm, cell_orm)):
            pad = np.pad(pixels, ((GUTTER, GUTTER), (GUTTER, GUTTER), (0, 0)), mode="wrap")
            y0, y1, x0, x1 = max(y - GUTTER, 0), min(y + h + GUTTER, edge), max(x - GUTTER, 0), min(x + w + GUTTER, edge)
            target[y0:y1, x0:x1] = pad[y0 - (y - GUTTER):y1 - (y - GUTTER), x0 - (x - GUTTER):x1 - (x - GUTTER)]
    return np.clip(colour, 0, 1), normal, orm


def atlas_material():
    """The kit's single opaque material: the atlas times the vertex tint (COLOR_0); painted once per Blender session."""
    existing = bpy.data.materials.get(MATERIAL)
    if existing is not None and ATLAS:
        return existing
    colour, normal, orm = paint_atlas()
    if existing is not None:
        return existing
    mat = bpy.data.materials.new(MATERIAL)
    mat.use_nodes = True
    tree = mat.node_tree
    bsdf = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")
    def texture(name, pixels, is_colour):
        node = tree.nodes.new("ShaderNodeTexImage")
        node.image = C["make_image"](name, pixels, is_colour)
        return node
    tint = tree.nodes.new("ShaderNodeVertexColor")
    tint.layer_name = "Col"
    multiply = tree.nodes.new("ShaderNodeMix")
    multiply.data_type = "RGBA"
    multiply.blend_type = "MULTIPLY"
    multiply.inputs[0].default_value = 1.0
    rgba_in = [s for s in multiply.inputs if s.type == "RGBA"]
    rgba_out = next(s for s in multiply.outputs if s.type == "RGBA")
    tree.links.new(texture("greyhaven-masonry-colour", colour, True).outputs["Color"], rgba_in[0])
    tree.links.new(tint.outputs["Color"], rgba_in[1])
    tree.links.new(rgba_out, bsdf.inputs["Base Color"])
    normal_node = tree.nodes.new("ShaderNodeNormalMap")
    tree.links.new(texture("greyhaven-masonry-normal", normal, False).outputs["Color"], normal_node.inputs["Color"])
    tree.links.new(normal_node.outputs["Normal"], bsdf.inputs["Normal"])
    separate = tree.nodes.new("ShaderNodeSeparateColor")
    tree.links.new(texture("greyhaven-masonry-orm", orm, False).outputs["Color"], separate.inputs["Color"])
    tree.links.new(separate.outputs["Green"], bsdf.inputs["Roughness"])
    tree.links.new(separate.outputs["Blue"], bsdf.inputs["Metallic"])
    return mat


def cell_uv(cell, u, v):
    """A cell-local (u, v), with v = 1 at the cell's top edge, as an atlas coordinate."""
    x, y, w, h = CELLS[cell]
    return ((x + u * w) / ATLAS_EDGE, 1 - (y + (1 - v) * h) / ATLAS_EDGE)


def relief(cell, u, v):
    """The face relief at a cell-local (u, v), in [-0.5, 0.5]-ish; u wraps."""
    pixels = ATLAS[cell]
    h, w = pixels.shape
    return float(pixels[int(np.clip((1 - v) * h, 0, h - 1)), int((u % 1.0) * w) % w])


# ---------------------------------------------------------------- mesh

def v3(x, y, z):
    return np.array((x, y, z), dtype=float)


def unit(v):
    return v / np.linalg.norm(v)


class Part:
    """One piece's mesh at one level, gathered in glTF axes, with per-corner UVs and tints."""

    def __init__(self, piece, level):
        # The source is full detail (level 0) on the finer grids.
        self.piece, self.level, self.source = piece, 0 if level == "source" else level, level == "source"
        self.points, self.faces, self.uvs, self.tints, self.smooth = [], [], [], [], []

    def vertex(self, point):
        self.points.append(tuple(float(c) for c in point))
        return len(self.points) - 1

    def face(self, indices, uvs, tints, smooth, outward):
        """A face whose winding is turned, if needed, so its normal points along ``outward``."""
        a, b, c = (np.array(self.points[i]) for i in indices[:3])
        normal = np.cross(b - a, c - a)
        if len(indices) == 4:
            d = np.array(self.points[indices[3]])
            normal = np.cross(c - a, d - b)
        if float(np.dot(normal, outward)) < 0:
            indices, uvs, tints = indices[::-1], uvs[::-1], tints[::-1]
        self.faces.append(list(indices))
        self.uvs.extend(uvs)
        self.tints.extend(tints)
        self.smooth.append(smooth)

    def mesh(self, name, collection):
        data = bpy.data.meshes.new(name)
        to_blender = C["to_blender"]
        data.from_pydata([tuple(to_blender(p)) for p in self.points], [], self.faces)
        data.uv_layers.new(name="UVMap")
        data.uv_layers[0].data.foreach_set("uv", np.array(self.uvs, dtype=np.float32).ravel())
        tint = data.color_attributes.new("Col", "FLOAT_COLOR", "CORNER")
        linear = np.array([srgb_to_linear(t) + (1.0,) for t in self.tints], dtype=np.float32)
        tint.data.foreach_set("color", linear.ravel())
        data.color_attributes.active_color = tint
        data.color_attributes.render_color_index = 0
        data.polygons.foreach_set("use_smooth", np.array(self.smooth, dtype=bool))
        data.update()
        data.materials.append(atlas_material())
        obj = bpy.data.objects.new(name, data)
        collection.objects.link(obj)
        return obj

    def triangles(self):
        return sum(len(f) - 2 for f in self.faces)


WHITE = (1.0, 1.0, 1.0)


def damp(y, bed):
    """The tint of a wall at height ``y`` over a bed at ``bed``: damp and mossy near the water."""
    t = float(np.clip(1 - (y - bed) / DAMP_RISE, 0, 1))
    return lerp3(WHITE, DAMP, t * t)


# ---------------------------------------------------------------- walls along a path

class Path:
    """A wall's face line at the top of its face (``y = -CAP_H``): ``point(s)`` and the face normal ``normal(s)`` (towards
    the water) for ``s`` in [0, length], in plan (x, z)."""

    def __init__(self, length, point, normal, texture_length=None):
        self.length, self.point, self.normal = length, point, normal
        self.texture_length = texture_length or length


def straight(x0, x1, z=0.0, normal=(0, 1)):
    """A straight face line from x0 to x1 (or along z when ``normal`` is along x)."""
    n = np.array(normal, dtype=float)
    if abs(n[1]) > 0.5:
        return Path(abs(x1 - x0), lambda s: np.array((x0 + math.copysign(s, x1 - x0), z)), lambda s: n)
    return Path(abs(x1 - x0), lambda s: np.array((z, x0 + math.copysign(s, x1 - x0))), lambda s: n)


def arc(radius, concave, angle=CURVE_ANGLE):
    """A 45 degree face line through the origin, symmetric about x = 0: concave (centre on the water side, +Z) or
    convex (centre on the bank side). Its texture runs 2 repeats, so neighbours continue the stone pattern."""
    half = math.radians(angle) / 2
    length = radius * 2 * half
    if concave:
        centre = np.array((0.0, radius))
        point = lambda s: centre + radius * np.array((math.sin(s / radius - half), -math.cos(s / radius - half)))
        normal = lambda s: np.array((-math.sin(s / radius - half), math.cos(s / radius - half)))
    else:
        centre = np.array((0.0, -radius))
        point = lambda s: centre + radius * np.array((math.sin(s / radius - half), math.cos(s / radius - half)))
        normal = lambda s: np.array((math.sin(s / radius - half), math.cos(s / radius - half)))
    return Path(length, point, normal, texture_length=4.0)


def mul3(a, b):
    return tuple(a[i] * b[i] for i in range(3))


def wall_face(p, path, top, bottom, cell, bed, key, step, fade=(True, True), batter=BATTER, trims=None, floor=None):
    """The face grid of a wall along ``path`` from ``top`` down to ``bottom``, leaning back by ``batter`` and displaced by
    the cell's stone relief above the coarsest level, the relief fading out over the last 0.15 m of each faded end so
    neighbours meet flush. Columns split at every texture repeat. ``trims(y)`` gives the face's (start, end) along the
    path at height ``y`` (inner corners, where two battered faces meet); ``floor(s)`` raises the bottom along the path
    (cheek walls over a flight), each column keeping the same number of rows."""
    repeat, tall = CELL_METRES[cell]
    tl = path.texture_length
    count = max(int(round(tl / step)), 1)
    split = [repeat * k for k in range(1, int(tl / repeat) + 1) if repeat * k < tl - 1e-6]
    columns = sorted(set([tl * i / count for i in range(count + 1)] + split))
    rows = max(int(math.ceil((top - bottom) / step - 1e-6)), 1)
    amplitude = DISPLACE if p.level < 2 else 0.0
    def span(y):
        return trims(y) if trims else (0.0, path.length)
    def height_at(t, j):
        s = path.length * t / tl
        low = floor(s) if floor else bottom
        return top - (top - low) * j / rows
    def position(t, y):
        s_lo, s_hi = span(y)
        s = s_lo + (s_hi - s_lo) * (t / tl)
        point, normal = path.point(s), path.normal(s)
        lean = batter * (top - y)
        fade_t = 1.0
        if fade[0]:
            fade_t = min(fade_t, float(np.clip((s - s_lo) / 0.15, 0, 1)))
        if fade[1]:
            fade_t = min(fade_t, float(np.clip((s_hi - s) / 0.15, 0, 1)))
        bump = amplitude * relief(cell, t / repeat, 1 + y / tall) * fade_t if amplitude else 0.0
        xz = point + normal * (lean + bump)
        return v3(xz[0], y, xz[1]), normal
    heights = [[height_at(t, j) for t in columns] for j in range(rows + 1)]
    grid = [[position(t, heights[j][i]) for i, t in enumerate(columns)] for j in range(rows + 1)]
    ids = [[p.vertex(pt) for pt, _ in row] for row in grid]
    for j in range(rows):
        for i in range(len(columns) - 1):
            r = math.floor(((columns[i] + columns[i + 1]) / 2) / repeat)
            corners = [(j, i), (j, i + 1), (j + 1, i + 1), (j + 1, i)]
            uvs = [cell_uv(cell, columns[b] / repeat - r, 1 + heights[a][b] / tall) for a, b in corners]
            tints = [damp(heights[a][b], bed) for a, b in corners]
            outward = grid[j][i][1]
            p.face([ids[a][b] for a, b in corners], uvs, tints, True, v3(outward[0], 0, outward[1]))


def end_face(p, path, s, top, bottom, cell, bed, inward, depth=WALL_T, batter=BATTER):
    """The open end of a wall at ``s``: from its battered face back ``depth`` into the bank."""
    point, normal = path.point(s), path.normal(s)
    repeat, tall = CELL_METRES[cell]
    back = point - normal * depth
    foot = point + normal * batter * (top - bottom)
    corners = [(point, top), (back, top), (back, bottom), (foot, bottom)]
    ids = [p.vertex(v3(xz[0], y, xz[1])) for xz, y in corners]
    u = lambda xz: float(np.linalg.norm(xz - back)) / repeat
    uvs = [cell_uv(cell, u(xz), 1 + y / tall) for xz, y in corners]
    tangent = np.array((-normal[1], normal[0]))
    out = tangent * (-1 if inward else 1)
    p.face(ids, uvs, [damp(y, bed) for _, y in corners], False, v3(out[0], 0, out[1]))


BURIED = (0.5, 0.46, 0.42)  # the tint of faces that stand against the bank


def closure(p, points, top, bottom, outward, cell="rubble"):
    """Flat faces along a plan polyline ``points`` ((x, z) pairs) from ``top`` down to ``bottom``, facing ``outward`` (a
    plan direction): the sides a piece keeps against the bank, so it reads solid from any side. Two triangles a segment."""
    repeat, tall = CELL_METRES[cell]
    out = np.array(outward, dtype=float)
    along = 0.0
    for a, b in zip(points, points[1:]):
        a, b = np.array(a, dtype=float), np.array(b, dtype=float)
        length = float(np.linalg.norm(b - a))
        ids = [p.vertex(v3(a[0], top, a[1])), p.vertex(v3(b[0], top, b[1])), p.vertex(v3(b[0], bottom, b[1])), p.vertex(v3(a[0], bottom, a[1]))]
        u0, u1 = (along % repeat) / repeat, (along % repeat + min(length, repeat)) / repeat
        uvs = [cell_uv(cell, u0, 1 + top / tall), cell_uv(cell, u1, 1 + top / tall), cell_uv(cell, u1, 1 + bottom / tall), cell_uv(cell, u0, 1 + bottom / tall)]
        p.face(ids, uvs, [BURIED] * 4, False, v3(out[0], 0, out[1]))
        along += length


def path_back(path, depth=WALL_T, segments=None):
    """Plan points along a path's back, ``depth`` behind its face line."""
    count = segments or max(1, int(math.ceil(path.length / 1.2)))
    return [path.point(path.length * i / count) - path.normal(path.length * i / count) * depth for i in range(count + 1)]


def block(p, plan, y0, y1, key, cell="stone", top_cell="slab", chamfer=0.03, tint=WHITE, top_tint=None, bed=-9.0, skip=()):
    """A dressed stone: a prism over the plan quad ``plan`` (four (x, z) corners in order round it) from ``y0`` to ``y1``,
    its top edges chamfered at full detail. ``skip`` names sides (side i runs from corner i to i + 1) left open because a
    neighbour hides them."""
    plan = [np.array(c, dtype=float) for c in plan]
    centre = sum(plan) / 4
    chamfer = chamfer if p.level == 0 else 0.0
    mid_y = y1 - chamfer
    top_tint = top_tint or tint
    tall = y1 - y0
    tops = [y1 + (between(-0.006, 0.006, key, "j", i) if p.level == 0 else 0.0) for i in range(4)]
    for i in range(4):
        if i in skip:
            continue
        a, b = plan[i], plan[(i + 1) % 4]
        along = min(float(np.linalg.norm(b - a)), 1.0)
        high = min(tall, 1.0)
        u0 = between(0, 1 - along, key, "u", i)
        v0 = between(0, 1 - high, key, "v", i)
        vm = v0 + high * (mid_y - y0) / tall
        ids = [p.vertex(v3(a[0], y0, a[1])), p.vertex(v3(b[0], y0, b[1])), p.vertex(v3(b[0], mid_y, b[1])), p.vertex(v3(a[0], mid_y, a[1]))]
        uvs = [cell_uv(cell, u0, v0), cell_uv(cell, u0 + along, v0), cell_uv(cell, u0 + along, vm), cell_uv(cell, u0, vm)]
        foot, head = mul3(damp(y0, bed), tint), mul3(damp(mid_y, bed), tint)
        side = (a + b) / 2 - centre
        p.face(ids, uvs, [foot, foot, head, head], False, v3(side[0], 0, side[1]))
    inset = []
    for c in plan:
        toward = centre - c
        d = float(np.linalg.norm(toward))
        inset.append(c + toward / d * min(chamfer * 1.41, d * 0.4) if chamfer else c.copy())
    if chamfer:
        for i in range(4):
            if i in skip:
                continue
            a, b, ia, ib = plan[i], plan[(i + 1) % 4], inset[i], inset[(i + 1) % 4]
            ids = [p.vertex(v3(a[0], mid_y, a[1])), p.vertex(v3(b[0], mid_y, b[1])), p.vertex(v3(ib[0], tops[(i + 1) % 4], ib[1])),
                   p.vertex(v3(ia[0], tops[i], ia[1]))]
            along = min(float(np.linalg.norm(b - a)), 1.0)
            u0 = between(0, 1 - along, key, "bu", i)
            uvs = [cell_uv(cell, u0, 0.02), cell_uv(cell, u0 + along, 0.02), cell_uv(cell, u0 + along, 0.05), cell_uv(cell, u0, 0.05)]
            side = (a + b) / 2 - centre
            head = mul3(damp(mid_y, bed), tint)
            p.face(ids, uvs, [head, head, top_tint, top_tint], False, v3(side[0], 0.7, side[1]))
    xs, zs = [c[0] for c in inset], [c[1] for c in inset]
    span_x, span_z = max(xs) - min(xs), max(zs) - min(zs)
    fit = min(1.0, 1.0 / max(span_x, span_z, 1e-6))
    ux = between(0, max(1 - span_x * fit, 0), key, "tu")
    uz = between(0, max(1 - span_z * fit, 0), key, "tv")
    ids = [p.vertex(v3(c[0], tops[i], c[1])) for i, c in enumerate(inset)]
    uvs = [cell_uv(top_cell, ux + (c[0] - min(xs)) * fit, uz + (c[1] - min(zs)) * fit) for c in inset]
    p.face(ids, uvs, [top_tint] * 4, False, v3(0, 1, 0))


def coping(p, path, key, s0=0.0, s1=None, back=WALL_T, over=CAP_OVER, bed=-9.0, old=0.35, strip_from=2):
    """The walkable coping along a path: dressed stones 0.35 to 0.7 m long with thin joints, tops at ``y = 0``; from level
    ``strip_from`` plain strips up to 2 m long. ``old`` is the share of stones gone mossy on top."""
    s1 = path.length if s1 is None else s1
    def corners(a, b):
        pa, na, pb, nb = path.point(a), path.normal(a), path.point(b), path.normal(b)
        return [pa + na * over, pb + nb * over, pb - nb * back, pa - na * back]
    if p.level >= strip_from:
        segments = max(1, int(math.ceil((s1 - s0) / 2.0)))
        for i in range(segments):
            a, b = s0 + (s1 - s0) * i / segments, s0 + (s1 - s0) * (i + 1) / segments
            block(p, corners(a, b), -CAP_H, 0.0, (key, "strip", i), skip=(2,))
        return
    cuts = [s0]
    i = 0
    while cuts[-1] < s1 - 1e-6:
        cuts.append(min(cuts[-1] + between(0.35, 0.7, key, "cut", i), s1))
        if s1 - cuts[-1] < 0.25:
            cuts[-1] = s1
        i += 1
    gap = 0.006 if p.level == 0 else 0.0
    for i in range(len(cuts) - 1):
        a, b = cuts[i] + (gap if i > 0 else 0), cuts[i + 1] - (gap if i < len(cuts) - 2 else 0)
        mossy = rnd(key, "moss", i) < old
        tint = lerp3(WHITE, (0.92, 0.95, 0.88), rnd(key, "t", i))
        top_tint = lerp3(tint, MOSS_TINT, between(0.5, 0.9, key, "mt", i)) if mossy else tint
        block(p, corners(a, b), -CAP_H - 0.02, between(-0.006, 0.0, key, "h", i), (key, i), top_cell="lichen" if mossy else "slab",
              tint=tint, top_tint=top_tint, skip=(2,))


def snap(name, xz, normal, y=0.0):
    return {"name": f"socket.snap.{name}", "position": [round(float(xz[0]), 6), round(y, 6), round(float(xz[1]), 6)],
            "yawDegrees": round(math.degrees(math.atan2(normal[0], normal[1])), 6)}


def attach(name, position, yaw=0.0):
    return {"name": f"socket.attach.{name}", "position": [round(float(c), 6) for c in position], "yawDegrees": round(yaw, 6)}


def face_step(p, cell="rubble"):
    return SOURCE_STEP[cell] if p.source else FACE_STEP[cell][p.level]


def wall_run(p, path, height, key, cell="rubble", ends=(True, True), cap=True):
    """A retaining wall along ``path``: face, ends, the back it keeps against the bank, and coping."""
    bed = -height
    top, bottom = -CAP_H, -height - BURY
    wall_face(p, path, top, bottom, cell, bed, key, face_step(p), fade=ends)
    if ends[0]:
        end_face(p, path, 0.0, top, bottom, cell, bed, inward=True)
    if ends[1]:
        end_face(p, path, path.length, top, bottom, cell, bed, inward=False)
    closure(p, path_back(path), 0.0, bottom, -path.normal(path.length / 2), cell)
    if cap:
        coping(p, path, (key, "cap"), bed=bed)


def wall_proxy(length, height, name="wall"):
    return C["proxy"](name, "solid", (-length / 2, -height - BURY, -WALL_T), (length / 2, 0.0, max(CAP_OVER, BATTER * height / 2)))


def straight_wall(p, length, height):
    path = straight(-length / 2, length / 2)
    wall_run(p, path, height, ("wall", length, height))
    return {"module": {"axis": "x", "length": length, "height": height},
            "sockets": [snap("left", (-length / 2, 0), (0, 1)), snap("right", (length / 2, 0), (0, 1))],
            "collisionProxies": [wall_proxy(length, height)]}


def prism_mesh(outline_top, outline_bottom):
    """A closed triangle mesh between two plan outlines (lists of (x, y, z), same count, counter-clockwise seen from
    above), wound outward."""
    n = len(outline_top)
    vertices = [list(map(lambda c: round(float(c), 3), v)) for v in outline_bottom + outline_top]
    triangles = []
    for i in range(n):
        j = (i + 1) % n
        triangles += [[i, j, n + j], [i, n + j, n + i]]
    for i in range(1, n - 1):
        triangles.append([0, i + 1, i])
        triangles.append([n, n + i, n + i + 1])
    # Wind outward: check one side face against the outline's centroid.
    centre = np.mean(np.array(vertices, dtype=float), axis=0)
    a, b, c = (np.array(vertices[k], dtype=float) for k in triangles[0])
    if float(np.dot(np.cross(b - a, c - a), (a + b + c) / 3 - centre)) < 0:
        triangles = [[t[0], t[2], t[1]] for t in triangles]
    return {"shape": "triangle-mesh", "vertices": vertices, "triangles": triangles}


def curve_wall(p, height, concave):
    radius = CURVE_OUTER_R if concave else CURVE_INNER_R
    path = arc(radius, concave)
    wall_run(p, path, height, ("curve", concave, height))
    a, b = path.point(0), path.point(path.length)
    na, nb = path.normal(0), path.normal(path.length)
    front = max(CAP_OVER, BATTER * height / 2)
    steps = 8
    outline = []
    for i in range(steps + 1):
        s = path.length * i / steps
        q, n = path.point(s), path.normal(s)
        outline.append(q + n * front)
    for i in range(steps, -1, -1):
        s = path.length * i / steps
        q, n = path.point(s), path.normal(s)
        outline.append(q - n * WALL_T)
    top = [(x, 0.0, z) for x, z in outline]
    bottom = [(x, -height - BURY, z) for x, z in outline]
    return {"module": {"kind": "arc", "angleDegrees": CURVE_ANGLE, "faceRadius": radius, "concave": concave, "height": height},
            "sockets": [snap("left", a, na), snap("right", b, nb)], "collisionMesh": prism_mesh(top, bottom)}


def quoins(p, corner, dir_a, dir_b, top, bottom, key, lean_a, lean_b, batter=BATTER, long=0.55, short=0.3, bed=-9.0):
    """Dressed corner stones in alternating courses at a convex corner: ``dir_a`` and ``dir_b`` run along the two faces
    away from the corner, ``lean_a`` and ``lean_b`` are the faces' outward normals."""
    corner = np.array(corner, dtype=float)
    da, db, la, lb = (np.array(v, dtype=float) for v in (dir_a, dir_b, lean_a, lean_b))
    y = top
    i = 0
    while y > bottom + 1e-6:
        y0 = max(y - QUOIN_H, bottom)
        mid = (y + y0) / 2
        off = batter * (top - mid) + QUOIN_PROUD
        k = corner + la * off + lb * off
        a_len, b_len = (long, short) if i % 2 == 0 else (short, long)
        plan = [k, k + da * a_len, k + da * a_len + db * b_len, k + db * b_len]
        # The two sides inside the wall are hidden.
        block(p, plan, y0 + 0.004, y - 0.004, (key, "q", i), cell="stone", top_cell="stone", chamfer=0.015,
              tint=lerp3(WHITE, (0.95, 0.94, 0.9), rnd(key, "qt", i)), bed=bed, skip=(2,))
        y = y0
        i += 1


def corner_wall(p, height, outer):
    """A 90 degree corner with 1 m legs, its corner at the origin: ``outer`` (convex, the water round the bank's corner)
    or inner (concave, the bank round the water's corner)."""
    key = ("corner", outer, height)
    bed = -height
    top, bottom = -CAP_H, -height - BURY
    step = face_step(p)
    if outer:
        leg_a = straight(-LEG, 0.0)                         # faces +Z
        leg_b = Path(LEG, lambda s: np.array((0.0, -s)), lambda s: np.array((1.0, 0.0)))  # faces +X, from the corner to z = -1
        wall_face(p, leg_a, top, bottom, "rubble", bed, key + ("a",), step, fade=(True, True))
        wall_face(p, leg_b, top, bottom, "rubble", bed, key + ("b",), step, fade=(True, True))
        end_face(p, leg_a, 0.0, top, bottom, "rubble", bed, inward=True)
        end_face(p, leg_b, LEG, top, bottom, "rubble", bed, inward=False)
        if p.level < 2:
            quoins(p, (0, 0), (-1, 0), (0, -1), top, bottom, key, (0, 1), (1, 0), bed=bed)
        cap_a = Path(LEG + CAP_OVER, lambda s: np.array((-LEG + s, 0.0)), lambda s: np.array((0.0, 1.0)))
        cap_b = Path(LEG - WALL_T, lambda s: np.array((0.0, -WALL_T - s)), lambda s: np.array((1.0, 0.0)))
        coping(p, cap_a, key + ("ca",), bed=bed)
        coping(p, cap_b, key + ("cb",), bed=bed)
        closure(p, [(-LEG, -WALL_T), (-WALL_T, -WALL_T)], 0.0, bottom, (0, -1))
        closure(p, [(-WALL_T, -WALL_T), (-WALL_T, -LEG)], 0.0, bottom, (-1, 0))
        proxies = [C["proxy"]("leg-a", "solid", (-LEG, -height - BURY, -WALL_T), (max(CAP_OVER, BATTER * height / 2), 0.0, max(CAP_OVER, BATTER * height / 2))),
                   C["proxy"]("leg-b", "solid", (-WALL_T, -height - BURY, -LEG), (max(CAP_OVER, BATTER * height / 2), 0.0, -WALL_T))]
        sockets = [snap("a", (-LEG, 0), (0, 1)), snap("b", (0, -LEG), (1, 0))]
    else:
        # Leg a faces +Z from x = -1 to the corner; leg b faces -X from the corner to z = +1. Both lean back, so each
        # face ends where the other's plane is at that height.
        leg_a = straight(-LEG, 0.0)
        leg_b = Path(LEG, lambda s: np.array((0.0, s)), lambda s: np.array((-1.0, 0.0)))
        trim_a = lambda y: (0.0, LEG - BATTER * (top - y))
        trim_b = lambda y: (BATTER * (top - y), LEG)
        wall_face(p, leg_a, top, bottom, "rubble", bed, key + ("a",), step, fade=(True, True), trims=trim_a)
        wall_face(p, leg_b, top, bottom, "rubble", bed, key + ("b",), step, fade=(True, True), trims=trim_b)
        end_face(p, leg_a, 0.0, top, bottom, "rubble", bed, inward=True)
        end_face(p, leg_b, LEG, top, bottom, "rubble", bed, inward=False)
        cap_a = Path(LEG + WALL_T, lambda s: np.array((-LEG + s, 0.0)), lambda s: np.array((0.0, 1.0)))
        cap_b = Path(LEG - CAP_OVER, lambda s: np.array((0.0, CAP_OVER + s)), lambda s: np.array((-1.0, 0.0)))
        coping(p, cap_a, key + ("ca",), bed=bed)
        coping(p, cap_b, key + ("cb",), bed=bed)
        closure(p, [(-LEG, -WALL_T), (WALL_T, -WALL_T)], 0.0, bottom, (0, -1))
        closure(p, [(WALL_T, -WALL_T), (WALL_T, LEG)], 0.0, bottom, (1, 0))
        proxies = [C["proxy"]("leg-a", "solid", (-LEG, -height - BURY, -WALL_T), (WALL_T, 0.0, 0.0)),
                   C["proxy"]("leg-b", "solid", (0.0, -height - BURY, 0.0), (WALL_T, 0.0, LEG))]
        sockets = [snap("a", (-LEG, 0), (0, 1)), snap("b", (0, LEG), (-1, 0))]
    return {"module": {"kind": "corner", "convex": outer, "leg": LEG, "height": height}, "sockets": sockets, "collisionProxies": proxies}


def cap_piece(p, length):
    """The coping course on its own: a walkable kerb ``CAP_H`` tall, to top a low bank edge or finish a wall run."""
    path = straight(-length / 2, length / 2)
    coping(p, path, ("capping", length), old=0.5, strip_from=1)
    closure(p, [(-length / 2, -WALL_T), (length / 2, -WALL_T)], 0.0, -CAP_H - 0.02, (0, -1))
    return {"module": {"axis": "x", "length": length, "height": CAP_H},
            "sockets": [snap("left", (-length / 2, 0), (0, 1)), snap("right", (length / 2, 0), (0, 1))],
            "collisionProxies": [C["proxy"]("cap", "solid", (-length / 2, -CAP_H, -WALL_T), (length / 2, 0.0, CAP_OVER))]}


# ---------------------------------------------------------------- steps and landing

def steps(p, height):
    """A flight set into the bank between two cheek walls, a 2 m module in place of a wall: it comes down towards the
    water (+Z) in ``RISE`` risers; its last tread ends on the face line one riser above the bed, where ``landing`` (or the
    bed) goes. The game's terrain cuts the bank away over its footprint (``module.cut``)."""
    key = ("steps", height)
    n = int(round(height / RISE))
    bed = -height
    half = STAIR_W / 2
    sill = 0.36
    z = lambda k: -(n - k) * TREAD  # riser k's line, k = 1 .. n; z(n) = 0 is the face line
    back = z(1) - sill
    proxies = []
    damp_at = lambda y: lerp3(WHITE, DAMP, float(np.clip(1 - (y - bed) / DAMP_RISE, 0, 1)) ** 2)
    # Treads: a pair of dressed stones split at a random point (one at the coarsest level), each nosing 3 cm over the
    # riser below.
    for k in range(1, n):
        y = -k * RISE
        z0, z1 = z(k), z(k + 1) + 0.03
        foot = y - RISE if k < n - 1 else -height - BURY
        split = between(-0.25, 0.25, key, "split", k) if p.level < 2 else None
        pieces = [(-half, split), (split, half)] if split is not None else [(-half, half)]
        gap = 0.005 if p.level == 0 else 0.0
        for j, (x0, x1) in enumerate(pieces):
            block(p, [(x0 + (gap if j else 0), z1), (x1 - (gap if j < len(pieces) - 1 else 0), z1), (x1 - (gap if j < len(pieces) - 1 else 0), z0),
                      (x0 + (gap if j else 0), z0)], foot, y + between(-0.005, 0.0, key, "ty", k, j), (key, "t", k, j),
                  cell="stone", top_cell="slab", chamfer=0.02, bed=bed, tint=damp_at(y), skip=(2,) if p.level < 2 else (1, 2, 3))
        proxies.append(C["proxy"](f"tread-{k}", "solid", (-half, -height - BURY, z0), (half, y, z(k + 1))))
    # The threshold at the top, flush with the bank: its front is the first riser.
    block(p, [(-half, z(1)), (half, z(1)), (half, back), (-half, back)], -RISE, 0.0, (key, "sill"), cell="stone",
          top_cell="slab", chamfer=0.02, bed=bed, skip=(2,))
    proxies.append(C["proxy"]("threshold", "solid", (-half, -RISE, back), (half, 0.0, z(1))))
    # Cheek walls: rubble towards the flight (down to the treads) and towards the water, coping on top.
    step = face_step(p, "coursed")
    def floor(s):
        ahead = back + s + step  # the next column's tread, so the face always reaches under the stone it meets
        for k in range(n - 1, 0, -1):
            if ahead >= z(k):
                return -k * RISE - 0.03
        return -CAP_H - 0.05
    for side in (-1, 1):
        inner, outer = side * half, side * 1.0
        cheek = Path(-back, lambda s, inner=inner: np.array((inner, back + s)), lambda s, side=side: np.array((-side, 0.0)))
        wall_face(p, cheek, -CAP_H, -height - BURY, "rubble", bed, key + ("cheek", side), step, fade=(True, True), batter=0.0, floor=floor)
        front = straight(min(inner, outer), max(inner, outer))
        wall_face(p, front, -CAP_H, -height - BURY, "rubble", bed, key + ("front", side), face_step(p), fade=(True, True))
        cap = Path(-back + CAP_OVER, lambda s, inner=inner: np.array((inner, back + s)), lambda s, side=side: np.array((-side, 0.0)))
        coping(p, cap, key + ("cap", side), back=abs(outer - inner), over=0.03, bed=bed)
        proxies.append(C["proxy"](f"cheek-{'left' if side < 0 else 'right'}", "solid",
                                  (min(inner, outer), -height - BURY, back), (max(inner, outer), 0.0, CAP_OVER)))
    for side in (-1, 1):
        closure(p, [(side * 1.0, back), (side * 1.0, 0.0)], 0.0, -height - BURY, (side, 0))
    closure(p, [(-1.0, back), (1.0, back)], 0.0, -height - BURY, (0, -1))
    return {"module": {"axis": "x", "length": 2.0, "height": height, "risers": n, "rise": RISE, "tread": TREAD, "clearWidth": STAIR_W,
                       "cut": {"min": [-1.0, -height, round(back, 6)], "max": [1.0, 0.0, 0.0]}},
            "sockets": [snap("left", (-1.0, 0), (0, 1)), snap("right", (1.0, 0), (0, 1)), attach("landing", (0.0, -(n - 1) * RISE, 0.0))],
            "collisionProxies": proxies}


def landing(p):
    """A platform of three slabs at the water (one at the coarser level), 2 m along the wall and 0.9 m out, its top at
    ``y = 0`` on the face line: it goes on a flight's ``socket.attach.landing``, one riser above the bed, or at the foot
    of any wall."""
    key = ("landing",)
    depth = 0.9
    foot = -RISE - BURY
    bed = -RISE
    cuts = [-1.0, between(-0.45, -0.25, key, 0), between(0.25, 0.45, key, 1), 1.0] if p.level == 0 else [-1.0, 1.0]
    for i in range(len(cuts) - 1):
        x0, x1 = cuts[i] + (0.005 if i else 0), cuts[i + 1] - (0.005 if i < len(cuts) - 2 else 0)
        block(p, [(x0, depth), (x1, depth), (x1, 0.0), (x0, 0.0)], foot, between(-0.006, 0.0, key, "y", i), (key, i), cell="stone",
              top_cell="slab", chamfer=0.025, bed=bed, tint=lerp3(WHITE, WET, 0.35), skip=(2,))
    closure(p, [(-1.0, 0.0), (1.0, 0.0)], 0.0, foot, (0, -1))
    return {"module": {"axis": "x", "length": 2.0, "depth": depth}, "sockets": [attach("steps", (0.0, 0.0, 0.0))],
            "collisionProxies": [C["proxy"]("landing", "solid", (-1.0, foot, 0.0), (1.0, 0.0, depth))]}


# ---------------------------------------------------------------- abutments

def abutment(p, height):
    """A coursed pier for the footbridge, 3 m wide and standing 0.4 m proud of the wall line, its paved seat flush with the
    bank and reaching 2.1 m back. Walls snap to its sides on the face line."""
    key = ("abutment", height)
    bed = -height
    top, bottom = -CAP_H, -height - BURY
    half = PIER_W / 2
    step = face_step(p, "coursed")
    front = straight(-half, half, z=PIER_PROJ)
    wall_face(p, front, top, bottom, "coursed", bed, key + ("front",), step, fade=(True, True), batter=0.02)
    for side in (-1, 1):
        ret = Path(PIER_PROJ, lambda s, side=side: np.array((side * half, PIER_PROJ - s)), lambda s, side=side: np.array((float(side), 0.0)))
        wall_face(p, ret, top, bottom, "coursed", bed, key + ("return", side), step, fade=(True, True), batter=0.0)
        if p.level < 2:
            quoins(p, (side * half, PIER_PROJ), (-side, 0), (0, -1), top, bottom, key + (side,), (0, 1), (side, 0), batter=0.0,
                   long=0.5, short=0.3, bed=bed)
    # The seat: a front kerb of long dressed stones, then paving back into the bank.
    kerb = straight(-half - 0.02, half + 0.02, z=PIER_PROJ)
    coping(p, kerb, key + ("kerb",), back=0.45, over=0.04, bed=bed, old=0.2)
    rows = [PIER_PROJ - 0.45, 0.0, -0.7, -1.4, -SEAT_BACK]
    for r in range(len(rows) - 1):
        z0, z1 = rows[r + 1], rows[r] - 0.005
        if p.level >= 1:  # one slab a row beyond full detail
            block(p, [(-half, z1), (half, z1), (half, z0), (-half, z0)], -0.2, -0.004, (key, "pave", r), top_cell="slab", skip=(0, 1, 2, 3))
            continue
        x = -half
        j = 0
        while x < half - 1e-6:
            x1 = min(x + between(0.55, 0.95, key, "pw", r, j), half)
            if half - x1 < 0.3:
                x1 = half
            block(p, [(x + 0.004, z1), (x1 - 0.004, z1), (x1 - 0.004, z0), (x + 0.004, z0)], -0.2, between(-0.008, -0.002, key, "py", r, j), (key, "pave", r, j),
                  cell="stone", top_cell="slab" if rnd(key, "pm", r, j) > 0.25 else "lichen", chamfer=0.015, skip=(0, 2) if r else (2,))
            x = x1
            j += 1
    for side in (-1, 1):
        closure(p, [(side * half, 0.0), (side * half, -WALL_T)], -0.2, bottom, (side, 0), "coursed")
    closure(p, [(-half, -WALL_T), (half, -WALL_T)], -0.2, bottom, (0, -1), "coursed")
    closure(p, [(-half, -SEAT_BACK), (half, -SEAT_BACK)], 0.0, -0.2, (0, -1), "coursed")
    return {"module": {"kind": "abutment", "width": PIER_W, "proud": PIER_PROJ, "seatBack": SEAT_BACK, "height": height,
                       "bridge": BRIDGE},
            "sockets": [snap("left", (-half, 0), (0, 1)), snap("right", (half, 0), (0, 1)), attach("bridge", (0.0, 0.0, 0.0))],
            "collisionProxies": [C["proxy"]("pier", "solid", (-half, -height - BURY, -WALL_T), (half, 0.0, PIER_PROJ + 0.04)),
                                 C["proxy"]("seat", "solid", (-half, -0.2, -SEAT_BACK), (half, 0.0, -WALL_T))]}


# ---------------------------------------------------------------- foundations and plinths

def foundation(p, width, depth):
    """A coursed foundation under a ``width`` x ``depth`` house footprint (outer wall faces at x = +-width/2, z =
    +-depth/2, the door side +Z), standing ``FOUND_OUT`` proud of the walls and ``FOUND_DEPTH`` deep, its top at the
    house's ground line."""
    key = ("foundation", width, depth)
    hx, hz = width / 2 + FOUND_OUT, depth / 2 + FOUND_OUT
    top, bottom = -0.12, -FOUND_DEPTH - BURY
    bed = -FOUND_DEPTH
    step = face_step(p, "coursed")
    sides = [
        (Path(2 * hx, lambda s: np.array((-hx + s, hz)), lambda s: np.array((0.0, 1.0)), texture_length=2 * hx), "front"),
        (Path(2 * hz, lambda s: np.array((hx, hz - s)), lambda s: np.array((1.0, 0.0)), texture_length=2 * hz), "right"),
        (Path(2 * hx, lambda s: np.array((hx - s, -hz)), lambda s: np.array((0.0, -1.0)), texture_length=2 * hx), "back"),
        (Path(2 * hz, lambda s: np.array((-hx, -hz + s)), lambda s: np.array((-1.0, 0.0)), texture_length=2 * hz), "left"),
    ]
    for path, name in sides:
        wall_face(p, path, top, bottom, "coursed", bed, key + (name,), step, fade=(True, True), batter=0.0)
    if p.level < 2:
        for cx, cz in ((hx, hz), (hx, -hz), (-hx, -hz), (-hx, hz)):
            sx, sz = math.copysign(1, cx), math.copysign(1, cz)
            quoins(p, (cx, cz), (-sx, 0), (0, -sz), top, bottom, key + (cx, cz), (0, sz), (sx, 0), batter=0.0, long=0.55, short=0.32, bed=bed)
    # A weathered plinth course round the top, 0.12 m, then the floor fill the house stands on.
    over = 0.03
    ring = [
        Path(2 * hx + 2 * over, lambda s: np.array((-hx - over + s, hz)), lambda s: np.array((0.0, 1.0))),
        Path(2 * hz - 0.8, lambda s: np.array((hx, hz - 0.4 - s)), lambda s: np.array((1.0, 0.0))),
        Path(2 * hx + 2 * over, lambda s: np.array((hx + over - s, -hz)), lambda s: np.array((0.0, -1.0))),
        Path(2 * hz - 0.8, lambda s: np.array((-hx, -hz + 0.4 + s)), lambda s: np.array((-1.0, 0.0))),
    ]
    for i, path in enumerate(ring):
        coping_course(p, path, key + ("ring", i), 0.4, over)
    inner = [(-hx + 0.4, hz - 0.4), (hx - 0.4, hz - 0.4), (hx - 0.4, -hz + 0.4), (-hx + 0.4, -hz + 0.4)]
    ids = [p.vertex(v3(x, -0.01, z)) for x, z in inner]
    p.face(ids, [cell_uv("stone", 0.02, 0.02), cell_uv("stone", 0.98, 0.02), cell_uv("stone", 0.98, 0.98), cell_uv("stone", 0.02, 0.98)],
           [BURIED] * 4, False, v3(0, 1, 0))
    return {"module": {"kind": "foundation", "footprint": [width, depth], "proud": FOUND_OUT, "depth": FOUND_DEPTH},
            "sockets": [attach("house", (0.0, 0.0, 0.0))],
            "collisionProxies": [C["proxy"]("foundation", "solid", (-hx, -FOUND_DEPTH - BURY, -hz), (hx, 0.0, hz))]}


def coping_course(p, path, key, back, over):
    """The 0.12 m plinth course along a foundation or plinth top."""
    if p.level == 2:
        block(p, [path.point(0) + path.normal(0) * over, path.point(path.length) + path.normal(path.length) * over,
                  path.point(path.length) - path.normal(path.length) * back, path.point(0) - path.normal(0) * back],
              -0.12, 0.0, key, skip=(2,))
        return
    s, i = 0.0, 0
    while s < path.length - 1e-6:
        s1 = min(s + between(0.5, 0.9, key, "c", i), path.length)
        if path.length - s1 < 0.3:
            s1 = path.length
        a, b = s + (0.004 if s > 0 else 0), s1 - (0.004 if s1 < path.length else 0)
        plan = [path.point(a) + path.normal(a) * over, path.point(b) + path.normal(b) * over, path.point(b) - path.normal(b) * back,
                path.point(a) - path.normal(a) * back]
        mossy = rnd(key, "m", i) < 0.25
        block(p, plan, -0.13, between(-0.004, 0.0, key, "h", i), (key, i), cell="stone", top_cell="lichen" if mossy else "slab", chamfer=0.03,
              skip=(2,))
        s = s1
        i += 1


def plinth(p, length=None, corner=False):
    """A foundation module along a house wall whose outer face runs on ``z = 0``: ``length`` along X, or ``corner``, a
    convex corner with 1 m legs along -X and -Z (the house's corner at the origin)."""
    key = ("plinth", length, corner)
    top, bottom = -0.12, -FOUND_DEPTH - BURY
    bed = -FOUND_DEPTH
    step = face_step(p, "coursed")
    o = FOUND_OUT
    if not corner:
        path = straight(-length / 2, length / 2, z=o)
        wall_face(p, path, top, bottom, "coursed", bed, key, step, fade=(True, True), batter=0.0)
        coping_course(p, straight(-length / 2, length / 2, z=o), key + ("cap",), WALL_T, 0.03)
        closure(p, [(-length / 2, o), (-length / 2, -WALL_T)], 0.0, bottom, (-1, 0), "coursed")
        closure(p, [(length / 2, -WALL_T), (length / 2, o)], 0.0, bottom, (1, 0), "coursed")
        closure(p, [(-length / 2, -WALL_T), (length / 2, -WALL_T)], 0.0, bottom, (0, -1), "coursed")
        return {"module": {"axis": "x", "length": length, "depth": FOUND_DEPTH, "proud": o},
                "sockets": [snap("left", (-length / 2, o), (0, 1), y=0.0), snap("right", (length / 2, o), (0, 1), y=0.0)],
                "collisionProxies": [C["proxy"]("plinth", "solid", (-length / 2, bottom, -WALL_T), (length / 2, 0.0, o))]}
    leg_a = Path(LEG + o, lambda s: np.array((-LEG + s, o)), lambda s: np.array((0.0, 1.0)))
    leg_b = Path(LEG + o, lambda s: np.array((o, o - s)), lambda s: np.array((1.0, 0.0)))
    wall_face(p, leg_a, top, bottom, "coursed", bed, key + ("a",), step, fade=(True, True), batter=0.0)
    wall_face(p, leg_b, top, bottom, "coursed", bed, key + ("b",), step, fade=(True, True), batter=0.0)
    if p.level < 2:
        quoins(p, (o, o), (-1, 0), (0, -1), top, bottom, key, (0, 1), (1, 0), batter=0.0, long=0.55, short=0.32, bed=bed)
    coping_course(p, Path(LEG + o + 0.03, lambda s: np.array((-LEG + s, o)), lambda s: np.array((0.0, 1.0))), key + ("ca",), WALL_T, 0.03)
    coping_course(p, Path(LEG - WALL_T + o, lambda s: np.array((o, o - WALL_T - s)), lambda s: np.array((1.0, 0.0))), key + ("cb",), WALL_T, 0.03)
    closure(p, [(-LEG, o), (-LEG, -WALL_T)], 0.0, bottom, (-1, 0), "coursed")
    closure(p, [(o, -LEG), (-WALL_T, -LEG)], 0.0, bottom, (0, -1), "coursed")
    closure(p, [(-LEG, -WALL_T), (-WALL_T, -WALL_T)], 0.0, bottom, (0, -1), "coursed")
    closure(p, [(-WALL_T, -WALL_T), (-WALL_T, -LEG)], 0.0, bottom, (-1, 0), "coursed")
    return {"module": {"kind": "corner", "convex": True, "leg": LEG, "depth": FOUND_DEPTH, "proud": o},
            "sockets": [snap("a", (-LEG, o), (0, 1)), snap("b", (o, -LEG), (1, 0))],
            "collisionProxies": [C["proxy"]("leg-a", "solid", (-LEG, bottom, -WALL_T), (o, 0.0, o)),
                                 C["proxy"]("leg-b", "solid", (-WALL_T, bottom, -LEG), (o, 0.0, -WALL_T))]}


# ---------------------------------------------------------------- bed stones

def lattice(seed):
    return np.random.RandomState(seed & 0x7FFFFFFF).rand(16, 16, 16)


def vnoise(points, freq, table):
    p = points * freq
    i0 = np.floor(p).astype(int)
    f = p - i0
    f = f * f * (3 - 2 * f)
    out = 0.0
    for dx in (0, 1):
        for dy in (0, 1):
            for dz in (0, 1):
                w = (f[:, 0] if dx else 1 - f[:, 0]) * (f[:, 1] if dy else 1 - f[:, 1]) * (f[:, 2] if dz else 1 - f[:, 2])
                out = out + w * table[(i0[:, 0] + dx) % 16, (i0[:, 1] + dy) % 16, (i0[:, 2] + dz) % 16]
    return out


def icosphere(subdivisions):
    bm = bmesh.new()
    bmesh.ops.create_icosphere(bm, subdivisions=subdivisions, radius=1.0)
    points = np.array([tuple(v.co) for v in bm.verts])
    faces = [[v.index for v in f.verts] for f in bm.faces]
    bm.free()
    return points[:, [0, 2, 1]] * np.array((1, 1, -1)), faces  # Blender (x, y, z) to glTF (x, z, -y)


def stone(p, centre, size, key, kind="boulder", flat=0.0, sink=0.35, moss=0.4, wet_line=WATERLINE, cell="boulder", seed=0):
    """A water-worn stone: an icosphere squashed to ``size`` (half extents x, y, z), lumpy, its top flattened by
    ``flat`` of its height and ``sink`` of it below the bed. Tinted wet below ``wet_line`` and mossy on top."""
    level = p.level
    subdiv = SOURCE_SUBDIV[kind] if p.source else STONE_SUBDIV[kind][level]
    unit_points, faces = icosphere(subdiv)
    table = lattice(9700 + seed)
    lump = 1 + 0.32 * (vnoise(unit_points + 3.1, 1.6, table) - 0.5) + 0.1 * (vnoise(unit_points + 7.7, 3.4, table) - 0.5)
    pts = unit_points * lump[:, None] * np.array(size)
    yaw = between(0, math.tau, key, "yaw")
    c, s = math.cos(yaw), math.sin(yaw)
    pts = np.stack([pts[:, 0] * c + pts[:, 2] * s, pts[:, 1], -pts[:, 0] * s + pts[:, 2] * c], -1)
    height = 2 * size[1]
    rise = size[1] - sink * height
    top = pts[:, 1].max()
    if flat:
        cap = top - flat * height
        pts[:, 1] = np.where(pts[:, 1] > cap, cap + (pts[:, 1] - cap) * 0.15, pts[:, 1])
    pts[:, 1] += rise
    pts += np.array(centre)
    ids = [p.vertex(pt) for pt in pts]
    # Box-project each face onto its dominant axis into a 1 m cell; stones are at most 1 m across.
    low = pts.min(axis=0)
    shift = (between(0, 0.1, key, "su"), between(0, 0.1, key, "sv"))
    mtable = lattice(9800 + seed)
    for face in faces:
        corners = pts[face]
        normal = np.cross(corners[1] - corners[0], corners[2] - corners[0])
        axis = int(np.argmax(np.abs(normal)))
        a, b = [(1, 2), (0, 2), (0, 1)][axis]
        uvs = [cell_uv(cell, min((pt[a] - low[a]) * 0.9 + shift[0], 1.0), min((pt[b] - low[b]) * 0.9 + shift[1], 1.0)) for pt in corners]
        tints = []
        for pt in corners:
            wet = float(np.clip((wet_line - pt[1]) / 0.12 + 0.5, 0, 1)) if wet_line is not None else 0.0
            up = (pt[1] - (centre[1] + rise)) / max(size[1], 1e-6)
            patch = float(vnoise(np.array([pt * 1.0]), 2.2, mtable)[0])
            m = moss * float(np.clip(up * 1.4, 0, 1)) * float(np.clip((patch - 0.35) * 3, 0, 1)) * (1 - wet)
            t = lerp3(WHITE, WET, wet)
            tints.append(lerp3(t, MOSS_TINT, m))
        p.face(list(ids[i] for i in face), uvs, tints, True, normal)
    return pts


def hull_mesh(points, keep=240):
    """A closed convex triangle mesh round ``points`` (glTF axes), wound outward, at most ``keep`` triangles."""
    bm = bmesh.new()
    verts = [bm.verts.new((float(x), float(y), float(z))) for x, y, z in points]
    bmesh.ops.convex_hull(bm, input=verts)
    for v in [v for v in bm.verts if not v.link_faces]:
        bm.verts.remove(v)
    bmesh.ops.triangulate(bm, faces=bm.faces[:])
    bm.normal_update()
    centre = np.mean(np.array([tuple(v.co) for v in bm.verts]), axis=0)
    for f in bm.faces:
        if float(np.dot(np.array(tuple(f.normal)), np.array(tuple(f.calc_center_median())) - centre)) < 0:
            f.normal_flip()
    bm.verts.index_update()
    vertices = [[round(v.co.x, 3), round(v.co.y, 3), round(v.co.z, 3)] for v in bm.verts]
    triangles = [[v.index for v in f.verts] for f in bm.faces]
    bm.free()
    if len(triangles) > keep:
        raise ValueError(f"collision hull has {len(triangles)} triangles, more than {keep}")
    return {"shape": "triangle-mesh", "vertices": vertices, "triangles": triangles}


BOULDERS = {
    "boulder-1": dict(size=(0.48, 0.32, 0.4), moss=0.6, seed=1),
    "boulder-2": dict(size=(0.36, 0.25, 0.3), moss=0.45, seed=2),
    "boulder-3": dict(size=(0.26, 0.18, 0.22), moss=0.3, seed=3),
}


def boulder(p, name):
    cfg = BOULDERS[name]
    pts = stone(p, (0.0, 0.0, 0.0), cfg["size"], ("boulder", name), kind="boulder", moss=cfg["moss"], seed=cfg["seed"])
    # The hull is the coarsest level's stone, at full size: cheap and close.
    coarse = Part(p.piece, 2)
    hull_pts = stone(coarse, (0.0, 0.0, 0.0), cfg["size"], ("boulder", name), kind="boulder", moss=0.0, seed=cfg["seed"])
    return {"bury": round(float(-pts[:, 1].min()), 3), "collisionMesh": hull_mesh(hull_pts[hull_pts[:, 1] > -0.05])}


def riffle(p, length):
    """Low stones across the channel in a loose band, mostly under water (``y = 0`` is the bed): the broken water of a
    riffle. Walk-through: no collision."""
    key = ("riffle", length)
    count = int(round(length * 5))
    placed = []
    for i in range(count):
        if p.level == 2 and (i % 2 or i == count - 1):
            continue
        x = -length / 2 + length * (i + 0.5) / count + between(-0.12, 0.12, key, "x", i)
        z = (x / length) * 0.5 + between(-0.35, 0.35, key, "z", i)
        r = between(0.1, 0.22, key, "r", i)
        stone(p, (x, 0.0, z), (r, r * between(0.6, 0.9, key, "h", i), r * between(0.7, 1.0, key, "d", i)), (key, i), kind="pebble",
              moss=0.3, sink=0.3, seed=20 + i)
        placed.append((x, z, r))
    return {"module": {"kind": "riffle", "across": length}, "collision": "none"}


def cascade(p, length):
    """A sill of big flat-topped stones across the channel along X, its crest on ``y = 0``; the bed upstream (-Z) lies
    0.1 m below the crest and downstream (+Z) ``DROP`` below it, with smaller stones at the foot. A walkable solid."""
    key = ("cascade", length)
    drop = 0.35
    count = int(round(length / 0.5))
    for i in range(count):
        x = -length / 2 + length * (i + 0.5) / count + between(-0.05, 0.05, key, "x", i)
        r = between(0.26, 0.32, key, "r", i)
        hy = between(0.2, 0.26, key, "h", i)
        stone(p, (x, -hy * 0.85 + between(-0.02, 0.02, key, "y", i), between(-0.05, 0.05, key, "z", i)), (r, hy, between(0.26, 0.34, key, "d", i)),
              (key, i), kind="sill", flat=0.18, sink=0.0, moss=0.25, wet_line=0.05, seed=40 + i)
    for i in range((count + 1) // 2 if p.level < 2 else 0):
        x = -length / 2 + length * (i + 0.5) / count + between(-0.2, 0.2, key, "fx", i)
        r = between(0.12, 0.2, key, "fr", i)
        stone(p, (x, -drop, between(0.38, 0.6, key, "fz", i)), (r, r * 0.6, r), (key, "foot", i), kind="pebble", sink=0.4, moss=0.0,
              wet_line=0.5, seed=60 + i)
    return {"module": {"kind": "cascade", "across": length, "drop": drop, "upstream": -0.1},
            "collisionProxies": [C["proxy"]("sill", "solid", (-length / 2, -drop - BURY, -0.3), (length / 2, -0.02, 0.3))]}


# ---------------------------------------------------------------- pieces

def wall_pieces():
    pieces = {}
    for name, h in HEIGHTS.items():
        pieces[f"wall-2m-{name}"] = lambda p, h=h: straight_wall(p, 2.0, h)
        pieces[f"wall-1m-{name}"] = lambda p, h=h: straight_wall(p, 1.0, h)
        pieces[f"curve-outer-{name}"] = lambda p, h=h: curve_wall(p, h, True)
        pieces[f"curve-inner-{name}"] = lambda p, h=h: curve_wall(p, h, False)
        pieces[f"corner-outer-{name}"] = lambda p, h=h: corner_wall(p, h, True)
        pieces[f"corner-inner-{name}"] = lambda p, h=h: corner_wall(p, h, False)
    return pieces


BUILDERS = {
    **wall_pieces(),
    "cap-2m": lambda p: cap_piece(p, 2.0),
    "cap-1m": lambda p: cap_piece(p, 1.0),
    **{f"steps-{name}": (lambda p, h=h: steps(p, h)) for name, h in HEIGHTS.items()},
    "landing": landing,
    **{f"abutment-{name}": (lambda p, h=h: abutment(p, h)) for name, h in HEIGHTS.items()},
    **{f"foundation-{name}": (lambda p, wd=wd: foundation(p, *wd)) for name, wd in FOOTPRINTS.items()},
    "plinth-2m": lambda p: plinth(p, 2.0),
    "plinth-1m": lambda p: plinth(p, 1.0),
    "plinth-corner": lambda p: plinth(p, corner=True),
    **{name: (lambda p, name=name: boulder(p, name)) for name in BOULDERS},
    "riffle-2m": lambda p: riffle(p, 2.0),
    "riffle-3m": lambda p: riffle(p, 3.0),
    "cascade-2m": lambda p: cascade(p, 2.0),
    "cascade-3m": lambda p: cascade(p, 3.0),
}
PIECES = tuple(BUILDERS)
# Levels each piece ships: a level only exists when it at most halves the one before (docs/kit-standard.md), and the
# coping, the landing slabs and the 1 m plinth have no third level that would.
LEVELS = {piece: (2 if piece in ("cap-2m", "cap-1m", "landing", "plinth-1m") else 3) for piece in PIECES}


def family(piece):
    head = piece.split("-")[0]
    return {"wall": "wall", "curve": "wall", "corner": "wall", "cap": "wall", "steps": "steps", "landing": "steps",
            "abutment": "abutment", "foundation": "foundation", "plinth": "foundation"}.get(head, "bed")


def build(piece, collection, level=0, location=(0, 0, 0), yaw=0.0):
    """One piece as one mesh object at ``location`` (glTF axes), with its snap and attach nodes as child empties."""
    atlas_material()  # paints the atlas, whose relief the wall faces are displaced by
    part = Part(piece, level)
    info = BUILDERS[piece](part)
    obj = part.mesh(f"greyhaven-masonry.{piece}", collection)
    obj.location = C["to_blender"](location)
    obj.rotation_euler = (0, 0, math.radians(yaw))
    for socket in info.get("sockets", []):
        node = C["empty"](socket["name"], collection, obj, socket["position"])
        node.rotation_euler = (0, 0, math.radians(socket["yawDegrees"]))
    info["triangles"] = part.triangles()
    return obj, info


def validate(arguments, inputs):
    if not isinstance(arguments, dict) or arguments.get("schemaVersion") != 1 or set(arguments) != {"schemaVersion", "piece", "level"}:
        raise ValueError("greyhaven-masonry arguments must be {schemaVersion: 1, piece, level}")
    if arguments["piece"] not in PIECES:
        raise ValueError(f"greyhaven-masonry piece must be one of {', '.join(PIECES)}")
    if arguments["level"] != "source" and arguments["level"] not in range(LEVELS[arguments["piece"]]):
        raise ValueError(f"greyhaven-masonry {arguments['piece']} has levels 0 to {LEVELS[arguments['piece']] - 1} and \"source\"")
    if set(inputs) != {"common"}:
        raise ValueError("greyhaven-masonry recipe takes exactly the input 'common' (kit_common.py)")


def generate(output_path, arguments, inputs):
    validate(arguments, inputs)
    use_common(inputs.load_source("common"))
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    piece, level = arguments["piece"], arguments["level"]
    obj, info = build(piece, bpy.context.scene.collection, level)
    bpy.ops.object.select_all(action="DESELECT")
    for selected in [obj] + list(obj.children_recursive):
        selected.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=output_path, export_format="GLB", use_selection=True, export_yup=True,
        export_texcoords=True, export_normals=True, export_tangents=False, export_vertex_color="MATERIAL", export_image_format="AUTO",
        export_animations=False, export_skins=False, export_morph=False, export_cameras=False, export_lights=False, export_extras=False)
    return {"recipe": RECIPE, "piece": piece, "family": family(piece), "level": level, "unit": "meter", "axes": "right-handed-y-up",
            "facing": "+Z", "bury": info.pop("bury", BURY), "triangleCount": info.pop("triangles"), **info}
