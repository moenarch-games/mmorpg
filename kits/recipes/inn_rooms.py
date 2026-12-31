"""The Greyhaven inn's drawn parts (kits/greyhaven-inn.md, asset-tooling#970): simple meshes with baked maps.

``inn.py`` owns the inn's layout and its colliders. This module, its declared input ``rooms``, builds the shell, the
furniture, the roof, the ceiling and the door, each as one material on unique UVs, high to low (docs/kit-standard.md#high-to-low):

- ``Part`` takes one description of a part and builds it twice. The **game mesh** is a box or a quad per timber, panel
  and item. The **source** is what a joiner and a mason would have made of it: single boards with gaps, laid stones,
  leaded panes, straps, nails and staves, with bumped grain and stone.
- ``bake`` bakes the source onto the game mesh (lod_bake.py): colour, an object-space normal map, and occlusion,
  roughness and metallic packed. Anything smaller than about 5 cm exists only there.

The wood is the village garden's oak atlas, cut from Poly Haven's CC0 ``old_planks_02`` photograph (village_garden.py),
regraded to the inn's own timber tones. Nothing is random: every variation is a SHA-256 of fixed keys.

Frame: glTF axes in metres (+Y up, the door on +Z), as ``inn.py``. A wall is built in its own coordinates
``(s, y, d)``: ``s`` along it, ``y`` up and ``d`` out of its outer face, or into the room from its inner face.
"""
import math

import bpy
import numpy as np

MATERIAL = "greyhaven-inn"
# Baked map sizes. The shell is about 400 m2: 2048 px is some 1.2 cm a texel, a pixel of the Greyhaven game camera.
# The roof's slopes are 160 m2, seen from above all day; the ceiling is hidden from whoever stands under it.
SIZES = {"shell": 2048, "furniture": 1024, "roof": 2048, "ceiling": 1024, "door": 512}
DATA_SHARE = 2              # the normal and packed maps are this many times smaller than the colour
SAMPLES, MARGIN = 4, 3
CAGE, REACH = 0.032, 0.09   # metres a bake ray starts out from the game mesh and travels in
CAVITY = 0.45               # how much of the baked occlusion also darkens the colour, for a reader of that map alone
SHARP = math.radians(35)

# sRGB tones of the oak, by use: the shell's frame sits under the roof's timber and beside the Outpost's.
TIMBER, FLOOR, BOARD, TOP = (0.37, 0.27, 0.19), (0.46, 0.36, 0.26), (0.47, 0.35, 0.24), (0.53, 0.40, 0.27)
DADO, SHUTTER, STAVE = (0.43, 0.32, 0.22), (0.34, 0.37, 0.33), (0.49, 0.37, 0.25)
SHINGLE, MOSS, CEILING, DOOR_OAK = (0.46, 0.39, 0.33), (0.33, 0.35, 0.21), (0.42, 0.32, 0.22), (0.50, 0.37, 0.25)
PLASTER, STONE, MORTAR = (0.83, 0.78, 0.68), (0.50, 0.485, 0.455), (0.42, 0.40, 0.36)
WHITE = (1.0, 1.0, 1.0)
# Plain source materials: (sRGB colour, metallic, roughness, noise frequency per metre, noise depth, bump metres).
PLAIN = {
    "plaster": (WHITE, 0.0, 0.92, 2.2, 0.10, 0.004), "stone": (WHITE, 0.0, 0.88, 9.0, 0.30, 0.008),
    "mortar": (MORTAR, 0.0, 0.95, 30.0, 0.25, 0.004), "glass": (WHITE, 0.0, 0.14, 1.5, 0.15, 0.0),
    "lead": ((0.20, 0.20, 0.20), 0.0, 0.55, 20.0, 0.1, 0.0), "iron": ((0.13, 0.12, 0.115), 0.7, 0.55, 14.0, 0.35, 0.002),
    "clay": (WHITE, 0.0, 0.45, 12.0, 0.15, 0.001), "soot": ((0.045, 0.04, 0.037), 0.0, 0.95, 6.0, 0.5, 0.004),
    "ash": ((0.34, 0.32, 0.30), 0.0, 0.98, 16.0, 0.3, 0.008), "dark": ((0.05, 0.04, 0.03), 0.0, 0.95, 5.0, 0.1, 0.0),
}
GLASS = (0.16, 0.21, 0.22)

L = {}  # inn.py's layout constants
G = {}  # village_garden.py's namespace


def use(layout, garden, common):
    L.clear(), G.clear()
    L.update(layout), G.update(garden)
    garden["use_inputs"](common)


def rnd(*keys):
    return G["C"]["rnd"]("greyhaven-inn", *keys)


def between(lo, hi, *keys):
    return lo + (hi - lo) * rnd(*keys)


def linear(colour):
    return np.array([G["C"]["srgb_to_linear"](c) for c in colour])


def times(colour, factor):
    return tuple(c * factor for c in colour)


def smoothstep(lo, hi, x):
    t = min(1.0, max(0.0, (x - lo) / (hi - lo)))
    return t * t * (3 - 2 * t)


# ---------------------------------------------------------------- source materials

def oak_material(wood):
    """The garden's oak atlas times the vertex tint, with the photograph's own grain as a bump."""
    name = f"{MATERIAL}-oak"
    existing = bpy.data.materials.get(name)
    if existing:
        return existing
    material = G["timber_material"](wood)
    material.name = name
    tree = material.node_tree
    bsdf = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")
    image = next(n for n in tree.nodes if n.type == "TEX_IMAGE")
    bump = tree.nodes.new("ShaderNodeBump")
    bump.inputs["Distance"].default_value = 0.012
    tree.links.new(image.outputs["Color"], bump.inputs["Height"])
    tree.links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    bsdf.inputs["Roughness"].default_value = 0.74
    return material


def plain_material(kind):
    """A tone times the vertex tint, varied and bumped by noise in the part's own metres."""
    name = f"{MATERIAL}-{kind}"
    existing = bpy.data.materials.get(name)
    if existing:
        return existing
    colour, metallic, roughness, frequency, depth, relief = PLAIN[kind]
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    tree = material.node_tree
    bsdf = next(n for n in tree.nodes if n.type == "BSDF_PRINCIPLED")
    where = tree.nodes.new("ShaderNodeTexCoord")
    noise = tree.nodes.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = frequency
    noise.inputs["Detail"].default_value = 6.0
    noise.inputs["Roughness"].default_value = 0.62
    tree.links.new(where.outputs["Object"], noise.inputs["Vector"])
    span = tree.nodes.new("ShaderNodeMapRange")
    span.inputs["From Min"].default_value, span.inputs["From Max"].default_value = 0.3, 0.7
    span.inputs["To Min"].default_value, span.inputs["To Max"].default_value = 1 - depth, 1 + depth
    tree.links.new(noise.outputs[0], span.inputs["Value"])
    tint = tree.nodes.new("ShaderNodeVertexColor")
    tint.layer_name = "Col"
    shade = tree.nodes.new("ShaderNodeVectorMath")
    shade.operation = "SCALE"
    tree.links.new(tint.outputs["Color"], shade.inputs[0])
    tree.links.new(span.outputs["Result"], shade.inputs["Scale"])
    tone = tree.nodes.new("ShaderNodeVectorMath")
    tone.operation = "MULTIPLY"
    tree.links.new(shade.outputs["Vector"], tone.inputs[0])
    tone.inputs[1].default_value = tuple(linear(colour))
    tree.links.new(tone.outputs["Vector"], bsdf.inputs["Base Color"])
    bsdf.inputs["Metallic"].default_value, bsdf.inputs["Roughness"].default_value = metallic, roughness
    if relief:
        bump = tree.nodes.new("ShaderNodeBump")
        bump.inputs["Distance"].default_value = relief
        bump.inputs["Strength"].default_value = 1.0
        tree.links.new(noise.outputs[0], bump.inputs["Height"])
        tree.links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    return material


# ---------------------------------------------------------------- one description, two meshes

AXES = {"x": 0, "y": 1, "z": 2}
SIDES = {"x-": (0, 0), "x+": (0, 1), "y-": (1, 0), "y+": (1, 1), "z-": (2, 0), "z+": (2, 1)}
IDENTITY = lambda p: p


class Part:
    """One part in glTF axes. A call with ``game`` false is left to the source; one with ``source`` false to the game mesh."""

    def __init__(self, source):
        self.source = source
        self.points, self.faces, self.uvs, self.tints, self.mats, self.kinds, self.smooth = [], [], [], [], [], [], []
        self.place = IDENTITY    # where the part being described stands
        self.weights, self.weight = [], 1.0   # texel density of the game mesh's faces, against the part's

    def polygon(self, points, outward, kind="oak", tint=WHITE, uvs=None, smooth=False, at=IDENTITY):
        """One face, wound so that ``outward`` (a direction in the same coordinates as ``points``) leaves it."""
        placed = lambda p: np.array(self.place(tuple(at(tuple(p)))), dtype=float)
        pts = [placed(p) for p in points]
        origin = np.mean([np.array(p, dtype=float) for p in points], axis=0)
        direction = placed(origin + np.array(outward, dtype=float)) - placed(origin)
        normal = sum((np.cross(a, b) for a, b in zip(pts, pts[1:] + pts[:1])), np.zeros(3))
        order = list(range(len(pts)))
        if float(normal @ direction) < 0:
            order.reverse()
        base = len(self.points)
        self.points += [tuple(pts[i]) for i in order]
        self.faces.append(list(range(base, base + len(pts))))
        uvs = uvs or [(0.0, 0.0)] * len(pts)
        tints = tint if isinstance(tint, list) else [tint] * len(pts)
        self.uvs += [uvs[i] for i in order]
        self.tints += [tuple(tints[i]) for i in order]
        if kind not in self.kinds:
            self.kinds.append(kind)
        self.mats.append(self.kinds.index(kind))
        self.smooth.append(smooth)
        self.weights.append(self.weight)

    def oak(self, tone, key, spread=0.12):
        """The tint that turns the garden's grey oak into ``tone``, a little different for every board."""
        shade = between(1 - spread, 1 + spread, key, "shade")
        warm = between(-0.03, 0.03, key, "warm")
        return tuple(linear(tone) / linear(tuple(G["OAK_GREY"])) * shade * np.array((1 + warm, 1.0, 1 - warm)))

    def box(self, lo, hi, kind="oak", *, grain=None, tone=TIMBER, key="", skip=(), at=IDENTITY, chamfer=0.008, wear=None,
            game=True, source=True, spread=0.12):
        """A box from ``lo`` to ``hi``. The source rounds its edges and runs the oak along ``grain``."""
        lo, hi = np.array(lo, dtype=float), np.array(hi, dtype=float)
        size = hi - lo
        if (size <= 1e-6).any() or not (source if self.source else game):
            return
        if not self.source:
            for side, (axis, end) in SIDES.items():
                if side in skip:
                    continue
                self.polygon(*self.side(lo, hi, axis, end), kind, at=at)
            return
        grain = int(np.argmax(size)) if grain is None else AXES[grain]
        key = (key, *(round(float(c), 3) for c in (*lo, *hi)))
        base = self.oak(tone, key, spread) if kind == "oak" else tuple(linear(tone) * between(1 - spread, 1 + spread, key, "shade")) if kind in ("stone", "plaster", "clay", "glass") else WHITE
        c = min(chamfer, *(size / 2.6))
        cell = G["OAKS"][int(rnd(key, "cell") * 3)]
        slide, start = rnd(key, "u"), 3 * rnd(key, "v")

        def corner(axis, i, j, k, inset):
            """The box's corner (i, j, k in 0..1) on the face of ``axis``: drawn in by the chamfer across that face."""
            p = np.array([hi[a] if s else lo[a] for a, s in enumerate((i, j, k))])
            for a, s in enumerate((i, j, k)):
                if a != axis:
                    p[a] += -c * inset if s else c * inset
            return p

        def uv(p, axis):
            if kind != "oak":
                return (0.0, 0.0)
            others = [a for a in range(3) if a != axis]
            if axis == grain:  # end grain
                return G["timber_uv"]("end", *(0.1 + 0.8 * (p[a] - lo[a]) / max(size[a], 0.2) for a in others))
            across = next(a for a in others if a != grain)
            width = max(size[across], 1e-6)
            u = (slide * (0.2 - width) + p[across] - lo[across]) / 0.2 if width < 0.2 else (p[across] - lo[across]) / width
            return G["timber_uv"](cell, min(1.0, max(0.0, u)), start + (p[grain] - lo[grain]) / 2.0)

        shade = lambda p, axis: times(base, (wear(p) if wear else 1.0) * (0.8 if kind == "oak" and axis == grain else 1.0))
        for side, (axis, end) in SIDES.items():
            points, outward = self.side(lo, hi, axis, end)
            signs = [[1 if p[a] > (lo[a] + hi[a]) / 2 else 0 for a in range(3)] for p in points]
            inner = [corner(axis, *s, 1) for s in signs]
            cells = max(1, math.ceil(size[grain] / 0.3)) if wear and axis != grain else 1
            self.strip(inner, outward, kind, lambda p, axis=axis: uv(p, axis), lambda p, axis=axis: shade(p, axis), at, cells, grain)
        for axis in range(3):  # the twelve chamfers, each running along ``axis``
            a, b = [k for k in range(3) if k != axis]
            for i in (0, 1):
                for j in (0, 1):
                    signs = [0, 0, 0]
                    signs[a], signs[b] = i, j
                    ends = []
                    for s in (0, 1):
                        signs[axis] = s
                        ends.append((corner(a, *signs, 1), corner(b, *signs, 1)))
                    outward = np.zeros(3)
                    outward[a], outward[b] = 2 * i - 1, 2 * j - 1
                    quad = [ends[0][0], ends[0][1], ends[1][1], ends[1][0]]
                    self.polygon(quad, outward, kind, [times(shade(p, axis), 1.12) for p in quad], [uv(p, a if axis != grain else a) for p in quad], at=at)
        for i in (0, 1):
            for j in (0, 1):
                for k in (0, 1):
                    tri = [corner(axis, i, j, k, 1) for axis in range(3)]
                    self.polygon(tri, (2 * i - 1, 2 * j - 1, 2 * k - 1), kind, [times(shade(p, 3), 1.12) for p in tri], [uv(tri[0], 0)] * 3, at=at)

    def strip(self, quad, outward, kind, uv, tint, at, cells, grain):
        """``quad`` in ``cells`` slices along the grain, so a tint can change along a board."""
        if cells == 1:
            self.polygon(quad, outward, kind, [tint(p) for p in quad], [uv(p) for p in quad], at=at)
            return
        low, high = min(p[grain] for p in quad), max(p[grain] for p in quad)
        for n in range(cells):
            a, b = low + (high - low) * n / cells, low + (high - low) * (n + 1) / cells
            piece = []
            for p in quad:
                q = np.array(p)
                q[grain] = a if p[grain] < (low + high) / 2 else b
                piece.append(q)
            self.polygon(piece, outward, kind, [tint(p) for p in piece], [uv(p) for p in piece], at=at)

    @staticmethod
    def side(lo, hi, axis, end):
        a, b = [k for k in range(3) if k != axis]
        points = []
        for u, v in ((0, 0), (1, 0), (1, 1), (0, 1)):
            p = np.zeros(3)
            p[axis], p[a], p[b] = (hi if end else lo)[axis], (hi if u else lo)[a], (hi if v else lo)[b]
            points.append(p)
        outward = np.zeros(3)
        outward[axis] = 1 if end else -1
        return points, outward

    def boards(self, lo, hi, across, count, *, grain, tone, key, skip=(), at=IDENTITY, gap=0.004, chamfer=0.004, wear=None, uneven=0.003, back=True):
        """One box in the game mesh; in the source ``count`` boards side by side over a dark back, their faces uneven."""
        if not self.source:
            self.box(lo, hi, skip=skip, at=at)
            return
        lo, hi, axis = np.array(lo, dtype=float), np.array(hi, dtype=float), AXES[across]
        cuts = [0.0]
        for n in range(count):
            cuts.append(cuts[-1] + between(0.8, 1.2, key, "width", n))
        cuts = lo[axis] + (hi[axis] - lo[axis]) * np.array(cuts) / cuts[-1]
        thin = [a for a in range(3) if a not in (axis, AXES[grain])][0]
        for n in range(count):
            a, b = lo.copy(), hi.copy()
            a[axis], b[axis] = cuts[n] + (gap / 2 if n else 0), cuts[n + 1] - (gap / 2 if n < count - 1 else 0)
            sink = uneven * rnd(key, "sink", n)
            a[thin] += min(sink, (hi - lo)[thin] / 4)
            b[thin] -= min(sink, (hi - lo)[thin] / 4)
            self.box(a, b, grain=grain, tone=tone, key=(key, n), at=at, chamfer=chamfer, wear=wear)
        inset = np.minimum((hi - lo) * 0.3, 0.012)
        if back:
            self.box(lo + inset, hi - inset, "dark", at=at, chamfer=0.001)

    def rect(self, lo, hi, axis, end, kind, *, at=IDENTITY, tone=WHITE, tint=None, step=0.0, game=True):
        """A flat rectangle (a box side) of the game mesh, and in the source, in ``step`` metre cells tinted by ``tint``."""
        lo, hi = np.array(lo, dtype=float), np.array(hi, dtype=float)
        if not self.source and not game:
            return
        points, outward = self.side(lo, hi, AXES[axis], end)
        if not self.source or not step:
            self.polygon(points, outward, kind, tuple(linear(tone)), at=at)
            return
        a, b = [k for k in range(3) if k != AXES[axis]]
        counts = [max(1, math.ceil((hi[k] - lo[k]) / step)) for k in (a, b)]
        base = linear(tone)
        for i in range(counts[0]):
            for j in range(counts[1]):
                quad = []
                for u, v in ((i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)):
                    p = points[0].copy()
                    p[a], p[b] = lo[a] + (hi[a] - lo[a]) * u / counts[0], lo[b] + (hi[b] - lo[b]) * v / counts[1]
                    quad.append(p)
                self.polygon(quad, outward, kind, [tuple(base * (tint(p) if tint else 1.0)) for p in quad], at=at)

    def prism(self, outline, back_at, front, kind="oak", *, key="", tone=TIMBER, at=IDENTITY, edges=None, back=False, along=(0, 1)):
        """A flat piece of any ``outline`` in the first two coordinates, from ``back_at`` to ``front`` in the third: its
        front, the sides whose ``edges`` are named (all, by default) and its ``back``. The oak runs along the outline's
        corners ``along``."""
        points = np.array(outline, dtype=float)
        way = points[along[1]] - points[along[0]]
        way = way / np.linalg.norm(way)
        reach, across = points @ way, points @ np.array((-way[1], way[0]))
        width, start = max(0.2, np.ptp(across)), 3 * rnd(key, "v")
        cell = G["OAKS"][int(rnd(key, "cell") * 3)]
        uvs = [G["timber_uv"](cell, float(a - across.min()) / width, start + float(r - reach.min()) / 2) for r, a in zip(reach, across)]
        tint = self.oak(tone, key) if kind == "oak" else WHITE
        middle = points.mean(axis=0)
        for shown, d, outward in ((True, front, 1), (back, back_at, -1)):
            if shown:
                self.polygon([(*p, d) for p in points], (0, 0, outward), kind, tint, uvs, at=at)
        for n in range(len(points)) if edges is None else edges:
            p, q = points[n], points[(n + 1) % len(points)]
            outward = np.array((q[1] - p[1], p[0] - q[0]))
            outward = outward if outward @ ((p + q) / 2 - middle) > 0 else -outward
            self.polygon([(*p, back_at), (*q, back_at), (*q, front), (*p, front)], (*outward, 0), kind, times(tint, 0.9),
                         [uvs[n], uvs[(n + 1) % len(points)]] * 2, at=at)

    def lathe(self, centre, rows, sides, kind="oak", *, tone=TOP, key="", at=IDENTITY, caps=(True, True), staves=0, turn=0.0, flat=False):
        """Rings of ``rows`` (radius, height) about a vertical axis. The source takes four times the sides, or ``staves``
        boards with a groove between each two."""
        count = max(sides * 4, 24) if self.source else sides
        if self.source and staves:
            count = staves * 4
        swell = 1.0 if self.source else 1 / math.sqrt(math.cos(math.pi / sides))  # midway between the arc and the chords
        base = lambda n: self.oak(tone, (key, n)) if kind == "oak" else tuple(linear(tone))
        length = sum(math.dist(p, q) for p, q in zip(rows, rows[1:]))
        run, rings = 0.0, []
        for index, (radius, y) in enumerate(rows):
            run += math.dist(rows[index - 1], rows[index]) if index else 0.0
            ring = []
            for n in range(count):
                angle = turn + 2 * math.pi * n / count
                r = radius * swell * (0.985 if self.source and staves and n % 4 == 0 else 1.0)
                ring.append((centre[0] + r * math.cos(angle), y, centre[1] + r * math.sin(angle)))
            rings.append((ring, run))
        for (lower, v0), (upper, v1) in zip(rings, rings[1:]):
            for n in range(count):
                m = (n + 1) % count
                angle = turn + 2 * math.pi * (n + 0.5) / count
                rise = lower[n][1] - upper[n][1]
                lean = math.dist(lower[n][::2], centre) - math.dist(upper[n][::2], centre)
                outward = (math.cos(angle) * abs(rise) , -lean * (1 if rise < 0 else -1), math.sin(angle) * abs(rise))
                outward = tuple(-c for c in outward) if rise > 0 else outward   # a row that comes back down lines a hollow
                stave = n // 4 if staves else 0
                cell = G["OAKS"][int(rnd(key, "stave", stave) * 3)]
                across = (n % 4) / 4 if staves else n / count
                uvs = [G["timber_uv"](cell, u, rnd(key, "v", stave) + v) for u, v in ((across, v0 / 2), (across + (0.25 if staves else 1 / count), v0 / 2), (across + (0.25 if staves else 1 / count), v1 / 2), (across, v1 / 2))]
                self.polygon([lower[n], lower[m], upper[m], upper[n]], outward, kind, base(stave), uvs, not flat, at)
        for wanted, (ring, _), up in ((caps[0], rings[0], -1), (caps[1], rings[-1], 1)):
            if wanted:
                middle = np.mean(ring, axis=0)
                uvs = [G["timber_uv"](G["OAKS"][1], 0.5 + (p[0] - middle[0]) * 1.6, (p[2] - middle[2]) / 2) for p in ring]
                self.polygon(ring, (0, up, 0), kind, times(base("cap"), 0.95), uvs, at=at)

    def object(self, name, collection, wood):
        data = bpy.data.meshes.new(name)
        data.from_pydata([tuple(G["C"]["to_blender"](p)) for p in self.points], [], self.faces)
        data.polygons.foreach_set("use_smooth", np.array(self.smooth if self.source else [False] * len(self.faces), dtype=bool))
        if self.source:
            data.uv_layers.new(name="UVMap").data.foreach_set("uv", np.array(self.uvs, dtype=np.float32).ravel())
            tint = data.color_attributes.new("Col", "FLOAT_COLOR", "CORNER")
            tint.data.foreach_set("color", np.array([(*t, 1.0) for t in self.tints], dtype=np.float32).ravel())
            for kind in self.kinds:
                data.materials.append(oak_material(wood) if kind == "oak" else plain_material(kind))
            data.polygons.foreach_set("material_index", np.array(self.mats, dtype=np.int32))
        else:
            data.attributes.new("weight", "FLOAT", "FACE").data.foreach_set("value", np.array(self.weights, dtype=np.float32))
        data.update()
        obj = bpy.data.objects.new(name, data)
        collection.objects.link(obj)
        return obj


# ---------------------------------------------------------------- the shell

PLINTH, SILL_TOP, HEAD, HEAD_TOP, PLATE = 0.5, 0.66, 2.1, 2.26, 3.0
RECESS = -0.02              # the plaster stands this far behind the wall's outer face, the timber this far before it
PROUD, BRACE_PROUD = 0.028, 0.016
JAMB, POST, CORNER = 0.14, 0.17, 0.25
EXTERIOR_POSTS = {"front": (-5.5, -1.9, 1.9, 5.5), "back": (-5.5, -1.75, 2.5, 4.6), "left": (-2.9, -0.9, 3.35), "right": (-2.9, -0.9, 2.9)}
# Braces rise from the first bay corner to the second: (foot, head) along the wall, under the head rail.
BRACES = {"front": ((-5.58, -6.5), (5.58, 6.5)), "back": ((-5.58, -6.5), (4.68, 6.0)), "left": ((-2.98, -4.1), (3.43, 4.5)), "right": ((-2.98, -4.1), (2.98, 4.1))}
INTERIOR_POSTS = {"front": (-5.7, -2.5, 2.3, 5.5), "back": (-5.7, -2.5, 2.3, 5.5), "left": (-2.4, 2.9), "right": (-2.4, 2.4)}
DADO_TOP, PLASTER_TOP = 0.95, 3.06   # the plaster ends above the ceiling, under the wall plates


def walls():
    """Each wall: its half length outside and inside, and its coordinates outside and inside as maps to glTF axes."""
    hx, hz, ix, iz = L["HX"], L["HZ"], L["IX"], L["IZ"]
    return {
        "front": (hx, ix, lambda p: (p[0], p[1], hz + p[2]), lambda p: (p[0], p[1], iz - p[2])),
        "back": (hx, ix, lambda p: (p[0], p[1], -hz - p[2]), lambda p: (p[0], p[1], -iz + p[2])),
        "left": (hz, iz, lambda p: (-hx - p[2], p[1], p[0]), lambda p: (-ix + p[2], p[1], p[0])),
        "right": (hz, iz, lambda p: (hx + p[2], p[1], p[0]), lambda p: (ix - p[2], p[1], p[0])),
    }


def openings(side):
    half = L["WINDOW"]["width"] / 2
    found = [(c - half, c + half, L["WINDOW"]["sill"], L["WINDOW"]["head"]) for c in L["WINDOWS"][side]]
    return found + ([(L["DOOR"]["x0"], L["DOOR"]["x1"], 0.0, L["DOOR"]["height"])] if side == "front" else [])


def panels(s0, s1, y0, y1, holes):
    """The rectangles of a face left free by ``holes``, as wide and then as tall as they go."""
    ss = sorted({s0, s1, *(min(max(v, s0), s1) for h in holes for v in h[:2])})
    ys = sorted({y0, y1, *(min(max(v, y0), y1) for h in holes for v in h[2:])})
    found = []
    for a, b in zip(ss, ss[1:]):
        runs = []
        for c, d in zip(ys, ys[1:]):
            s, y = (a + b) / 2, (c + d) / 2
            if any(h[0] < s < h[1] and h[2] < y < h[3] for h in holes):
                continue
            if runs and abs(runs[-1][1] - c) < 1e-9:
                runs[-1] = (runs[-1][0], d)
            else:
                runs.append((c, d))
        for c, d in runs:
            previous = next((f for f in found if abs(f[1] - a) < 1e-9 and f[2:] == (c, d)), None)
            if previous:
                found[found.index(previous)] = (previous[0], b, c, d)
            else:
                found.append((a, b, c, d))
    return [f for f in found if f[1] - f[0] > 0.02 and f[3] - f[2] > 0.02]


def weathering(side, windows):
    """The plaster's stains outside: splashed earth at its foot, and streaks under the window sills."""
    def tint(p):
        s, y = p[0], p[1]
        splash = 0.30 * (1 - smoothstep(PLINTH, 1.15 + 0.3 * rnd(side, "splash", round(s * 2)), y))
        streak = max((0.22 * (1 - smoothstep(0.35, 0.62, abs(s - (a + b) / 2))) * smoothstep(0.5, 1.0, y) * (1 - smoothstep(0.98, 1.05, y)) for a, b, c, _ in windows if c > 0), default=0.0)
        eave = 0.14 * smoothstep(2.5, 3.1, y)
        dirt = min(0.45, splash + streak + eave) * between(0.75, 1.25, side, "dirt", round(s, 2), round(y, 2))
        return np.array((1 - dirt, 1 - 1.08 * dirt, 1 - 1.22 * dirt))
    return tint


def smoke(side):
    """The plaster's stains inside: smoke towards the ceiling, and hands along the dado."""
    def tint(p):
        dirt = 0.24 * smoothstep(1.7, 3.0, p[1]) + 0.12 * (1 - smoothstep(0.95, 1.35, p[1]))
        dirt *= between(0.9, 1.1, side, "smoke", round(p[0], 2), round(p[1], 2))
        return np.array((1 - dirt, 1 - 1.1 * dirt, 1 - 1.3 * dirt))
    return tint


def timber(part, s0, s1, y0, y1, at, key, proud=PROUD, back=-0.05, skip=("z-",), tone=TIMBER):
    part.box((s0, y0, back), (s1, y1, proud), at=at, key=key, skip=skip, tone=tone, chamfer=0.012,
             wear=lambda p: 1 - 0.22 * (1 - smoothstep(0.5, 1.3, p[1])))


def exterior(part, side, half, at):
    holes = openings(side)
    windows, doors = [h for h in holes if h[2] > 0], [h for h in holes if h[2] == 0]
    edge = half - CORNER + PROUD
    # The frame: a sill beam on the plinth, posts on it, a head rail over the windows and the top plate.
    members = []
    door_posts = [(a, b, 0.0, PLATE) for h in doors for a, b in ((h[0] - POST, h[0]), (h[1], h[1] + POST))]
    jambs = [(a, b, SILL_TOP, HEAD) for h in windows for a, b in ((h[0] - JAMB, h[0]), (h[1], h[1] + JAMB))]
    posts = [(c - POST / 2, c + POST / 2, SILL_TOP, PLATE) for c in EXTERIOR_POSTS[side]]
    members += door_posts + jambs + posts
    members += [(a, b, PLINTH, SILL_TOP) for a, b, *_ in panels(-edge, edge, PLINTH, SILL_TOP, [(d[0] - POST, d[1] + POST, 0, 9) for d in doors])]
    blocks = [(p[0], p[1], 0, 9) for p in posts + door_posts] + [(d[0], d[1], 0, 9) for d in doors]
    members += [(a, b, HEAD, HEAD_TOP) for a, b, *_ in panels(-edge, edge, HEAD, HEAD_TOP, blocks)]
    members += [(d[0], d[1], d[3], d[3] + 0.16) for d in doors]
    for index, (s0, s1, y0, y1) in enumerate(members):
        ends = ("y-", "y+") if y1 - y0 > s1 - s0 else ("x-", "x+")
        timber(part, s0, s1, y0, y1, at, (side, "frame", index), skip=("z-", *ends))
    timber(part, -edge, edge, PLATE, L["WALL_H"], at, (side, "plate"), skip=("z-", "x-", "x+", "y+"))
    for index, (foot, head) in enumerate(BRACES[side]):
        a, b = np.array((foot, SILL_TOP - 0.05)), np.array((head, HEAD + 0.05))
        length, along = float(np.linalg.norm(b - a)), (b - a) / np.linalg.norm(b - a)
        across = np.array((-along[1], along[0]))
        turned = lambda p, a=a, along=along, across=across: at((*(a + along * p[0] + across * p[1]), p[2]))
        part.box((0, -0.07, -0.05), (length, 0.07, BRACE_PROUD), at=turned, key=(side, "brace", index), skip=("z-", "x-", "x+"), chamfer=0.012)
    # The plaster between the timbers, and the oak pins of the posts' joints.
    tint = weathering(side, windows)
    for s0, s1, y0, y1 in panels(-edge, edge, SILL_TOP, PLATE, [*members, *holes]):
        part.rect((s0, y0, RECESS), (s1, y1, RECESS), "z", 1, "plaster", at=at, tone=PLASTER, tint=tint, step=0.2)
    if part.source:
        for s0, s1, y0, y1 in posts + door_posts:
            for y in (HEAD + 0.05, HEAD + 0.12, PLATE + 0.06, SILL_TOP - 0.06):
                s = (s0 + s1) / 2 + between(-0.03, 0.03, side, "pin", s0, y)
                part.box((s - 0.011, y - 0.011, 0), (s + 0.011, y + 0.011, PROUD + 0.006), at=at, tone=times(TIMBER, 0.7), key="pin", chamfer=0.004)
    plinth(part, side, half, at, doors)
    for index, hole in enumerate(windows):
        window(part, side, index, hole, at)


def plinth(part, side, half, at, doors):
    """Laid stones to the frame's sill, their top weathered back under it."""
    out, end = 0.035, half + 0.035
    spans = [(a, b) for a, b, *_ in panels(-end, end, 0.0, PLINTH, [(d[0] - POST, d[1] + POST, 0, 9) for d in doors])]
    for index, (s0, s1) in enumerate(spans):
        if not part.source:
            part.polygon([(s0, 0, out), (s1, 0, out), (s1, 0.46, out), (s0, 0.46, out)], (0, 0, 1), at=at)
            part.polygon([(s0, 0.46, out), (s1, 0.46, out), (s1, PLINTH, -0.03), (s0, PLINTH, -0.03)], (0, 1, 1), at=at)
            for s, sign in ((s0, -1), (s1, 1)):
                if abs(abs(s) - end) > 1e-6:
                    part.polygon([(s, 0, out), (s, 0, -0.05), (s, PLINTH, -0.05), (s, 0.46, out)], (sign, 0, 0), at=at)
            continue
        part.rect((s0, 0, out - 0.014), (s1, 0.455, out - 0.014), "z", 1, "mortar", at=at)
        part.polygon([(s0, 0.455, out - 0.008), (s1, 0.455, out - 0.008), (s1, PLINTH, -0.03), (s0, PLINTH, -0.03)], (0, 1, 1), "mortar", at=at)
        for course, (y0, y1) in enumerate(((-0.03, 0.235), (0.245, 0.462))):
            s = s0
            while s < s1 - 1e-6:
                e = s + between(0.26, 0.58, side, index, "stone", course, round(s, 3))
                e = s1 if s1 - e < 0.2 else e
                damp = lambda p: 0.68 + 0.32 * smoothstep(0.0, 0.3, p[1])
                bulge = between(-0.006, 0.006, side, "bulge", course, round(s, 3))
                part.box((s + 0.006, y0, -0.05), (e - 0.006, y1, out + bulge), "stone", at=at, tone=STONE, key=(side, course),
                         chamfer=0.018, wear=damp, grain="x", spread=0.2)
                s = e


def window(part, side, index, hole, at):
    """A glazed opening through the wall: oak linings, leaded glass behind a cross of bars, a sill and two shutters."""
    s0, s1, y0, y1 = hole
    depth = L["T"]
    middle, centre, half = -depth / 2, ((s0 + s1) / 2, (y0 + y1) / 2), 0.026
    for axis, end, lo, hi in (("x", 1, (s0, y0, -depth), (s0, y1, RECESS)), ("x", 0, (s1, y0, -depth), (s1, y1, RECESS)),
                              ("y", 1, (s0, y0, -depth), (s1, y0, RECESS)), ("y", 0, (s0, y1, -depth), (s1, y1, RECESS))):
        a, b = np.array(lo, dtype=float), np.array(hi, dtype=float)
        if part.source:  # a lining board behind the game mesh's quad
            (a if end else b)[AXES[axis]] += -0.03 if end else 0.03
            part.box(a, b, at=at, key=(side, index, "lining", axis, end), chamfer=0.004, tone=times(TIMBER, 0.92))
        else:
            part.rect(a, b, axis, end, "oak", at=at)
    for end in (0, 1):  # seen from the street and from the room
        d = middle + (0.004 if end else -0.004)
        if not part.source:
            part.rect((s0, y0, d), (s1, y1, d), "z", end, "glass", at=at)
            continue
        columns, rows = 6, 6
        for i in range(columns):
            for j in range(rows):
                a, b = (s0 + (s1 - s0) * i / columns, y0 + (y1 - y0) * j / rows), (s0 + (s1 - s0) * (i + 1) / columns, y0 + (y1 - y0) * (j + 1) / rows)
                tilt = lambda k: d + (0.002 * (2 * rnd(side, index, "tilt", i, j, k) - 1))
                quad = [(a[0], a[1], tilt(0)), (b[0], a[1], tilt(1)), (b[0], b[1], tilt(2)), (a[0], b[1], tilt(3))]
                part.polygon(quad, (0, 0, 1 if end else -1), "glass", tuple(linear(GLASS) * between(0.6, 1.5, side, index, "pane", i, j)), at=at)
        out = lambda depth: (d, d + depth) if end else (d - depth, d)
        for i in range(1, columns):
            s = s0 + (s1 - s0) * i / columns
            part.box((s - 0.007, y0, out(0.006)[0]), (s + 0.007, y1, out(0.006)[1]), "lead", at=at, chamfer=0.002)
        for j in range(1, rows):
            y = y0 + (y1 - y0) * j / rows
            part.box((s0, y - 0.007, out(0.006)[0]), (s1, y + 0.007, out(0.006)[1]), "lead", at=at, chamfer=0.002)
    front, back = middle + 0.02, middle - 0.02
    for lo, hi, ends in (((centre[0] - half, y0, back), (centre[0] + half, y1, front), ("x-", "x+", "y-", "y+")), ((s0, centre[1] - half, back), (s1, centre[1] + half, front), ("x-", "x+", "y-", "y+"))):
        part.box(lo, hi, at=at, key=(side, index, "bar", lo[1]), skip=ends, chamfer=0.006)
    part.box((s0 - JAMB - 0.03, y0 - 0.08, -0.06), (s1 + JAMB + 0.03, y0, 0.06), at=at, key=(side, index, "sill"), skip=("z-",), chamfer=0.012)
    if part.source:  # inside: a sill board and an architrave
        inside = walls()[side][3]
        for lo, hi in (((s0 - 0.1, y0 - 0.05, -0.01), (s1 + 0.1, y0, 0.026)), ((s0 - 0.09, y1, -0.01), (s1 + 0.09, y1 + 0.09, 0.02)),
                       ((s0 - 0.09, y0, -0.01), (s0, y1, 0.016)), ((s1, y0, -0.01), (s1 + 0.09, y1, 0.016))):
            part.box(lo, hi, at=inside, key=(side, index, "architrave", lo[0], lo[1]), chamfer=0.006)
    for sign in (-1, 1):
        a, b = sorted((s0 - 0.03, s0 - 0.51) if sign < 0 else (s1 + 0.03, s1 + 0.51))
        shutter(part, (a, y0 + 0.01), (b, y1 - 0.01), -sign, at, (side, index, sign))


def shutter(part, lo, hi, hinge, at, key):
    """An open shutter, folded back on the wall: four boards, two ledges and the straps they hang by."""
    back, face = PROUD + 0.002, PROUD + 0.034
    part.boards((lo[0], lo[1], back), (hi[0], hi[1], face), "x", 4, grain="y", tone=SHUTTER, key=key, at=at, skip=("z-",), gap=0.006)
    if not part.source:
        return
    for y in (lo[1] + 0.17, hi[1] - 0.17):
        part.box((lo[0] + 0.02, y - 0.05, face - 0.004), (hi[0] - 0.02, y + 0.05, face + 0.016), at=at, tone=times(SHUTTER, 0.9), key=(key, y), chamfer=0.006)
        s0, s1 = (lo[0], hi[0] - 0.1) if hinge < 0 else (lo[0] + 0.1, hi[0])
        part.box((s0, y - 0.016, face + 0.01), (s1, y + 0.016, face + 0.021), "iron", at=at, chamfer=0.003)


def interior(part, side, half, at):
    """A boarded dado, plaster over it to the ceiling, and the frame's posts showing."""
    holes = openings(side)
    doors = [h for h in holes if h[2] == 0]
    for index, (s0, s1, *_) in enumerate(panels(-half, half, 0, 1, doors)):
        if not part.source:
            part.rect((s0, 0, 0), (s1, DADO_TOP, 0), "z", 1, "oak", at=at)
        else:
            part.boards((s0, 0.0, -0.03), (s1, DADO_TOP - 0.03, 0.004), "x", max(1, round((s1 - s0) / 0.17)), grain="y", tone=DADO, key=(side, "dado", index), at=at,
                        wear=lambda p: 0.7 + 0.3 * smoothstep(0.0, 0.35, p[1]))
            part.box((s0, DADO_TOP - 0.065, -0.02), (s1, DADO_TOP - 0.01, 0.026), at=at, key=(side, "cap", index), chamfer=0.012)
            part.box((s0, 0.0, -0.02), (s1, 0.12, 0.018), at=at, key=(side, "skirting", index), chamfer=0.006)
    tint = smoke(side)
    for s0, s1, y0, y1 in panels(-half, half, DADO_TOP, PLASTER_TOP, holes):
        part.rect((s0, y0, 0), (s1, y1, 0), "z", 1, "plaster", at=at, tone=PLASTER, tint=tint, step=0.25)
    for index, s in enumerate(INTERIOR_POSTS[side]):
        part.box((s - 0.08, 0.0, -0.03), (s + 0.08, L["WALL_H"], 0.04), at=at, key=(side, "inner-post", index), skip=("z-", "y-"), chamfer=0.014)
    if part.source:
        for h in doors:
            for lo, hi in (((h[0] - 0.1, 0, -0.01), (h[0], h[3], 0.02)), ((h[1], 0, -0.01), (h[1] + 0.1, h[3], 0.02)), ((h[0] - 0.1, h[3], -0.01), (h[1] + 0.1, h[3] + 0.12, 0.024))):
                part.box(lo, hi, at=at, key=(side, "door-architrave", lo[0], lo[1]), chamfer=0.006)


def doorway(part, at):
    """The door's oak linings and its stone threshold."""
    x0, x1, h, t = L["DOOR"]["x0"], L["DOOR"]["x1"], L["DOOR"]["height"], L["T"]
    for axis, end, lo, hi in (("x", 1, (x0, 0, -t), (x0, h, 0)), ("x", 0, (x1, 0, -t), (x1, h, 0)), ("y", 0, (x0, h, -t), (x1, h, 0))):
        a, b = np.array(lo, dtype=float), np.array(hi, dtype=float)
        if part.source:
            (a if end else b)[AXES[axis]] += -0.03 if end else 0.03
            part.box(a, b, at=at, key=("door-lining", axis, end), chamfer=0.004)
        else:
            part.rect(a, b, axis, end, "oak", at=at)
    part.box((x0, 0 if not part.source else -0.1, -t), (x1, L["FLOOR_T"], 0.12), "stone", at=at, tone=times(STONE, 1.05), key="threshold", skip=("y-", "z-"), chamfer=0.01,
             grain="x", wear=lambda p: 0.8 + 0.25 * (1 - smoothstep(0.1, 0.5, abs(p[0]))))


def floor(part):
    """Oak boards along X in staggered lengths, worn pale from the door to the bar and dark round the hearth."""
    ix, iz, top = L["IX"], L["IZ"], L["FLOOR_T"]
    if not part.source:
        part.rect((-ix, top, -iz), (ix, top, iz), "y", 1, "oak")
        return
    def wear(p):
        path = max(1 - smoothstep(0.35, 1.3, abs(p[0] - 0.9 * smoothstep(1.0, -2.0, p[2]))), 1 - smoothstep(0.2, 1.0, math.hypot((p[0] - 4.2) / 2.2, p[2] + 2.0)))
        hearth = 1 - smoothstep(0.2, 1.3, math.hypot(p[0] + 5.7, max(0.0, abs(p[2]) - 0.5)))
        edge = 1 - smoothstep(0.0, 0.5, min(ix - abs(p[0]), iz - abs(p[2])))
        return 1.0 + 0.26 * path - 0.42 * hearth - 0.2 * edge
    part.rect((-ix, top - 0.012, -iz), (ix, top - 0.012, iz), "y", 1, "dark")
    z, row = -iz, 0
    while z < iz - 1e-6:
        e = z + between(0.17, 0.24, "floor", row)
        e = iz if iz - e < 0.12 else e
        x, n = -ix - between(0.0, 2.4, "floor", row, "start"), 0
        while x < ix:
            f = x + between(2.2, 4.2, "floor", row, n)
            a, b = max(x, -ix), min(f, ix)
            if b - a > 0.02:
                drop = 0.003 * rnd("floor", row, n, "drop")
                part.box((a + 0.0025, top - 0.03, z + 0.003), (b - 0.0025, top - drop, e - 0.003), grain="x", tone=FLOOR, key=("floor", row, n), chamfer=0.004, wear=wear, spread=0.16)
                for end in (a + 0.05, b - 0.05):
                    for across in (z + 0.045, e - 0.045):
                        part.box((end - 0.007, top - 0.02, across - 0.007), (end + 0.007, top + 0.0015, across + 0.007), "iron", chamfer=0.002)
            x, n = f, n + 1
        z, row = e, row + 1


def shell(part):
    """The shell into ``part``: the walls first, then the floor; returns how many game faces the walls take."""
    for side, (outer, inner, outside, inside) in walls().items():
        exterior(part, side, outer, outside)
        interior(part, side, inner, inside)
    hx, hz, p = L["HX"], L["HZ"], PROUD
    for sx in (-1, 1):
        for sz in (-1, 1):  # the corner posts, from the plinth to the roof
            x, z = sorted((sx * (hx + p), sx * (hx + p - CORNER))), sorted((sz * (hz + p), sz * (hz + p - CORNER)))
            part.box((x[0], PLINTH, z[0]), (x[1], L["WALL_H"], z[1]), key=("corner", sx, sz), skip=("y-", "y+", "x+" if sx < 0 else "x-", "z+" if sz < 0 else "z-"), chamfer=0.018,
                     wear=lambda q: 1 - 0.22 * (1 - smoothstep(0.5, 1.3, q[1])))
            if not part.source:  # of its inner sides, only the strip that stands out of the plaster shows
                inner_x, inner_z = x[sx < 0], z[sz < 0]
                near = lambda values, sign: (values[1] - 0.055, values[1]) if sign > 0 else (values[0], values[0] + 0.055)
                (za, zb), (xa, xb) = near(z, sz), near(x, sx)
                part.rect((inner_x, PLINTH, za), (inner_x, L["WALL_H"], zb), "x", sx < 0, "oak")
                part.rect((xa, PLINTH, inner_z), (xb, L["WALL_H"], inner_z), "z", sz < 0, "oak")
    doorway(part, walls()["front"][2])
    # The wall plates, whose tops and inner faces show when the roof and ceiling are hidden.
    ix, iz, y = L["IX"], L["IZ"], L["WALL_H"]
    for shown, lo, hi in (("z-", (-hx - p, iz), (hx + p, hz + p)), ("z+", (-hx - p, -hz - p), (hx + p, -iz)), ("x+", (-hx - p, -iz), (-ix, iz)), ("x-", (ix, -iz), (hx + p, iz))):
        part.box((lo[0], PLASTER_TOP, lo[1]), (hi[0], y, hi[1]), key=("plate-top", lo), skip=[side for side in SIDES if side not in (shown, "y+")], chamfer=0.006)
    walls_end = len(part.faces)
    floor(part)
    return walls_end


# ---------------------------------------------------------------- the roof, the ceiling and the door

SLAB = 0.12                 # the roof's thickness, plumb
VERGE = 0.06                # the bargeboards' thickness, at the roof's two ends
BARGE = 0.19                # their depth, plumb
COURSES = 24                # shingle courses from the eave to the ridge
GABLE_PROUD = {"rafter": 0.034, "post": PROUD, "brace": BRACE_PROUD}
HIDDEN = 0.12               # texel density of a face that only closes the mesh: the roof's underside, the ceiling's top


def patches(*keys, size=1.0):
    """Smooth blotches in [0, 1] over a plane, ``size`` metres apart: rnd at the lattice, eased between."""
    def value(a, b):
        a, b = a / size, b / size
        i, j = math.floor(a), math.floor(b)
        u, v = smoothstep(0, 1, a - i), smoothstep(0, 1, b - j)
        row = lambda n: rnd(*keys, i, n) * (1 - u) + rnd(*keys, i + 1, n) * u
        return row(j) * (1 - v) + row(j + 1) * v
    return value


def pitch():
    """The roof's run from ridge to eave, the eave's top and the rise over the run."""
    run = L["HZ"] + L["EAVE_OUT"]
    under = L["WALL_H"] - (L["RIDGE_Y"] - SLAB - L["WALL_H"]) * L["EAVE_OUT"] / L["HZ"]
    return run, under + SLAB, (L["RIDGE_Y"] - SLAB - under) / run


def shingles(part, sign, half, length, at):
    """One slope's oak shingles, each lapping the two below, greyed by weather and mossed towards the eave."""
    show, moss, stain = length / COURSES, patches("moss", sign, size=1.3), patches("stain", sign, size=2.1)
    green = np.array(part.oak(MOSS, "moss", 0.0))
    part.rect((-half, 0, -0.024), (half, length, -0.024), "z", 1, "dark", at=at)
    for course in range(COURSES):
        x, n = -half - between(0.0, 0.15, "shingle", sign, course), 0
        while x < half:
            key = ("shingle", sign, course, n)
            e = x + between(0.11, 0.23, key, "width")
            a, b = max(x + 0.003, -half), min(e - 0.003, half)
            x, n = e, n + 1
            if b - a < 0.03:
                continue
            foot = course * show + (between(-0.014, 0.014, key, "slip") if course else 0.0)
            head = min(length, foot + show * 1.5)
            butt, lean = 0.020 + between(-0.004, 0.005, key, "lift"), between(-0.0025, 0.0025, key, "lean")
            tone = np.array(part.oak(SHINGLE, key, 0.24))
            middle = ((a + b) / 2, foot + show / 2)
            grown = 0.42 * smoothstep(0.52, 0.85, moss(*middle) + 0.16 * (1 - foot / length)) * between(0.6, 1.2, key, "grown")
            tone = (tone * (1 - grown) + green * grown) * (0.80 + 0.34 * stain(*middle))
            cell, slide, start = G["OAKS"][int(rnd(key, "cell") * 3)], rnd(key, "u"), 3 * rnd(key, "v")
            uv = lambda s, t: G["timber_uv"](cell, min(1.0, (slide * (0.2 - min(b - a, 0.2)) + s - a) / 0.2), start + t / 2)
            top = [(a, foot, butt - lean), (b, foot, butt + lean), (b, head, -0.014), (a, head, -0.014)]
            shades = [tuple(tone * 0.98)] * 2 + [tuple(tone * 0.72)] * 2    # darker up under the next course
            part.polygon(top, (0, 0, 1), "oak", shades, [uv(p[0], p[1] - foot) for p in top], at=at)
            for p, q, outward in ((top[0], top[1], (0, -1, 0)), (top[1], top[2], (1, 0, 0)), (top[3], top[0], (-1, 0, 0))):
                edge = [p, q, (q[0], q[1], -0.022), (p[0], p[1], -0.022)]
                part.polygon(edge, outward, "oak", tuple(tone * 0.62), [uv(c[0], c[1] - foot) for c in edge], at=at)


def gable(part, side, at, top, rise):
    """The triangle over a side wall: plaster in a frame of rafters, a collar, posts and braces."""
    under = lambda s: top - SLAB - rise * abs(s)          # the roof's underside over ``s`` along the wall
    low = lambda s: under(s) - 0.18                       # the rafters' lower edge
    base, half = L["WALL_H"], L["HZ"]
    if not part.source:
        part.polygon([(-half, base, RECESS), (half, base, RECESS), (0, under(0), RECESS)], (0, 0, 1), "plaster", at=at)
    else:
        mottle, step = patches(side, "gable", size=0.8), 0.2
        base_tone = linear(PLASTER)
        count = round(2 * half / step)
        for n in range(count):
            a, b = -half + step * n, -half + step * (n + 1)
            rows = max(1, math.ceil((max(under(a), under(b)) - base) / step))
            quads = [[(s, base + (under(s) - base) * t, RECESS) for s, t in ((a, k / rows), (b, k / rows), (b, (k + 1) / rows), (a, (k + 1) / rows))] for k in range(rows)]
            for quad in quads:
                def tint(p):
                    dirt = (0.16 * (1 - smoothstep(0.0, 0.5, under(p[0]) - 0.15 - p[1])) + 0.10 * (1 - smoothstep(0.0, 0.4, p[1] - base)) + 0.12 * mottle(p[0], p[1]))
                    return tuple(base_tone * np.array((1 - dirt, 1 - 1.08 * dirt, 1 - 1.22 * dirt)))
                part.polygon(quad, (0, 0, 1), "plaster", [tint(p) for p in quad], at=at)
    reach = lambda y: (low(0) - y) / rise                 # how far along the wall the rafters' lower edge is at ``y``
    y0, y1, post, queen = 4.24, 4.38, POST / 2, 1.95
    for sign in (-1, 1):
        part.prism([(sign * half, base), (0, under(0)), (0, low(0)), (sign * reach(base), base)], -0.05, GABLE_PROUD["rafter"], key=(side, "rafter", sign), at=at, edges=(2,))
        part.prism([(sign * queen - post, base), (sign * queen + post, base), (sign * queen + post, y0), (sign * queen - post, y0)], -0.05, GABLE_PROUD["post"], key=(side, "queen", sign), at=at, edges=(1, 3))
        for name, foot, head in (("outer", (sign * 3.45, base), (sign * (queen + post), 3.98)), ("inner", (sign * (post + 0.02), base), (sign * (queen - post), 4.12))):
            a, b = np.array(foot), np.array(head)
            along = (b - a) / np.linalg.norm(b - a)
            drop = np.array((0.0, 0.14 / abs(along[0])))    # its depth, plumb
            level = 0.14 / abs(along[1])                    # and along the plate it stands on
            outline = [a, b, b - drop, a - np.sign(along[0]) * np.array((-level, 0.0))]
            part.prism([tuple(p) for p in outline], -0.05, GABLE_PROUD["brace"], key=(side, "brace", name, sign), at=at, edges=(0, 2))
    part.prism([(-reach(y0), y0), (reach(y0), y0), (reach(y1), y1), (-reach(y1), y1)], -0.05, GABLE_PROUD["post"], key=(side, "collar"), at=at, edges=(0, 2))
    for lo, hi in ((base, y0), (y1, low(0) + 0.05)):
        part.prism([(-post, lo), (post, lo), (post, hi), (-post, hi)], -0.05, GABLE_PROUD["post"] - 0.003, key=(side, "king", lo), at=at, edges=(1, 3))
    if part.source:
        for s, y in ((queen, base + 0.09), (-queen, base + 0.09), (queen, y0 + 0.07), (-queen, y0 + 0.07), (0.0, y0 + 0.07), (0.0, base + 0.09), (0.0, low(0) - 0.02)):
            for shift in (-0.03, 0.03):
                part.box((s + shift - 0.011, y - 0.011, 0), (s + shift + 0.011, y + 0.011, PROUD + 0.009), at=at, tone=times(TIMBER, 0.7), key="pin", chamfer=0.004)


def roof(part):
    """Two shingled slopes closed below by their boards, bargeboards, a ridge log and the framed gables."""
    run, top, rise = pitch()
    ridge, hx, hz = L["RIDGE_Y"], L["HX"], L["HZ"]
    end = hx + L["EAVE_OUT"]
    log, deep = 0.095, BARGE + 0.095 * rise + 0.01        # the ridge log's half width and its depth, past the bargeboards
    half, length, foot = end - VERGE, math.hypot(run, ridge - top), top - SLAB
    under = lambda z: ridge - SLAB - rise * abs(z)
    for sign in (-1, 1):
        # The slope's own coordinates: along the eave, up the slope, out of it.
        at = lambda p, sign=sign: (p[0], top + (p[1] * (ridge - top) + p[2] * run) / length, sign * (run + (-p[1] * run + p[2] * (ridge - top)) / length))
        if not part.source:
            part.rect((-half, 0, 0), (half, length, 0), "z", 1, "oak", at=at)
            part.rect((-half, foot, sign * run), (half, top, sign * run), "z", sign > 0, "oak")
            down = lambda x0, x1, z0, z1: part.polygon([(x, under(z), sign * z) for x, z in ((x0, z0), (x1, z0), (x1, z1), (x0, z1))], (0, -1, 0))
            down(-half, half, hz, run)
            for x in (-1, 1):
                down(*sorted((x * hx, x * half)), 0.0, hz)
            part.weight = HIDDEN
            down(-hx, hx, 0.0, hz)
            part.weight = 1.0
        else:
            shingles(part, sign, half, length, at)
            z0, z1 = sorted((sign * run, sign * (run - 0.03)))
            for n, (a, b) in enumerate(zip(np.linspace(-half, half, 5), np.linspace(-half, half, 5)[1:])):
                part.box((a + 0.002, foot - 0.004, z0), (b - 0.002, top - 0.028, z1), key=("fascia", sign, n), chamfer=0.006)
            # Below: the boards the shingles are nailed to, and the rafters' tails.
            below = lambda p, sign=sign: (p[0], under(p[1]) + p[2], sign * p[1])
            for n in range(9):
                a, b = run - 0.225 - 0.62 * n + 0.004, run - 0.225 - 0.62 * (n - 1)
                part.box((-half, max(a, 0.0), 0.002), (half, min(b, run - 0.032), 0.024), at=below, key=("sheathing", sign, n), tone=times(BOARD, 0.8), chamfer=0.003)
            for n in range(16):
                x = -half + 0.35 + (2 * half - 0.7) * n / 15
                part.box((x - 0.045, 0.0, -0.022), (x + 0.045, run - 0.032, 0.01), at=below, key=("tail", sign, n), chamfer=0.006)
        for x in (-1, 1):
            # A bargeboard, butted to the ridge log and cut level at the eave.
            face = lambda p, x=x, sign=sign: (x * (half + p[2]), p[1], sign * p[0])
            outline = [(run, foot), (run, top), (log, ridge - rise * log), (log, ridge - rise * log - BARGE), (run - (foot - top + BARGE) / rise, foot)]
            part.prism(outline, 0.0, VERGE, key=("barge", x, sign), at=face, edges=(0, 1, 3, 4), back=True, along=(1, 2))
            if part.source:
                for z in (run - 0.12, run - 0.2, log + 0.05):
                    y = ridge - rise * z - 0.09
                    part.box((z - 0.012, y - 0.012, VERGE - 0.01), (z + 0.012, y + 0.012, VERGE + 0.006), "iron", at=face, chamfer=0.005)
    if part.source:
        cuts = np.linspace(-end, end, 6)
        for n, (a, b) in enumerate(zip(cuts, cuts[1:])):
            part.box((a, ridge - deep, -log), (b - (0.004 if n < 4 else 0), ridge, log), key=("ridge", n), chamfer=0.018)
    else:
        part.box((-end, ridge - deep, -log), (end, ridge, log), key="ridge")
    for side in ("left", "right"):
        gable(part, side, walls()[side][2], ridge, rise)


def ceiling(part):
    """Boards on eight oak beams, smoked over the hearth and the bar."""
    ix, iz, y = L["IX"], L["IZ"], L["CEILING_Y"]
    beams = [-ix + 0.8 + 1.6 * n for n in range(8)]
    smoked = patches("ceiling", size=1.6)
    def soot(p):
        hearth = 1 - smoothstep(0.4, 3.2, math.hypot(p[0] + ix, p[2]))
        bar = 1 - smoothstep(0.5, 2.5, math.hypot((p[0] - 4.2) / 1.8, p[2] + 2.8))
        return 1.08 - 0.5 * hearth - 0.14 * bar - 0.2 * smoked(p[0], p[2])
    if not part.source:
        stops = [-ix, *(x + s * 0.08 for x in beams for s in (-1, 1)), ix]
        for a, b in zip(stops[::2], stops[1::2]):
            part.rect((a, y, -iz), (b, y, iz), "y", 0, "oak")
        part.weight = HIDDEN
        part.rect((-ix, y + L["CEILING_T"], -iz), (ix, y + L["CEILING_T"], iz), "y", 1, "oak")
        part.weight = 1.0
    else:
        part.box((-ix, y + 0.02, -iz), (ix, y + L["CEILING_T"] - 0.01, iz), "dark", chamfer=0.001)
        z, row = -iz, 0
        while z < iz - 1e-6:
            e = z + between(0.18, 0.27, "ceiling", row)
            e = iz if iz - e < 0.14 else e
            joints = [-ix, *(x for n, x in enumerate(beams) if (n + 2 * row) % 5 == 0), ix]    # boards butt over a beam
            for n, (a, b) in enumerate(zip(joints, joints[1:])):
                part.box((a + 0.002, y + 0.006 * rnd("ceiling", row, n, "sag"), z + 0.003), (b - 0.002, y + L["CEILING_T"], e - 0.003), grain="x", tone=CEILING, key=("ceiling", row, n), chamfer=0.005, wear=soot, spread=0.16)
            z, row = e, row + 1
    for n, x in enumerate(beams):
        part.box((x - 0.08, y - 0.2, -iz), (x + 0.08, y + (0.0 if not part.source else 0.02), iz), key=("ceiling-beam", n), skip=("y+", "z-", "z+"), chamfer=0.016, wear=lambda p: 0.55 + 0.45 * soot(p))


def door(part):
    """The leaf: planks on ledges and a brace inside, strap hinges and a pull on both faces. Its hinge is the origin."""
    leaf, foot = L["LEAF"], L["FLOOR_T"]
    x0, x1, y1, half = leaf["gap"], leaf["gap"] + leaf["width"] - 0.002, foot + leaf["height"], leaf["thickness"] / 2
    grip = (x1 - 0.138, foot + 1.0)
    def worn(p):
        splash = 0.34 * (1 - smoothstep(0.0, 0.5, p[1] - foot))
        hands = 0.16 * (1 - smoothstep(0.08, 0.4, math.hypot(p[0] - grip[0], (p[1] - grip[1] - 0.05) / 1.4)))
        return 1.0 - splash + hands
    part.boards((x0, foot, -half), (x1, y1, half), "x", 6, grain="y", tone=DOOR_OAK, key="door", gap=0.006, chamfer=0.006, wear=worn)
    straps = (foot + 0.35, foot + leaf["height"] - 0.35)
    for sign in (-1, 1):   # outside, then inside
        at = lambda p, sign=sign: (p[0], p[1], -sign * (half + p[2]))
        ledge = 0.0 if sign < 0 else 0.022
        if part.source:
            if ledge:
                for y in straps:
                    part.box((x0 + 0.03, y - 0.085, -0.01), (x1 - 0.03, y + 0.085, ledge), at=at, key=("ledge", y), chamfer=0.01, grain="x")
                a, b = np.array((x0 + 0.1, straps[0] + 0.085)), np.array((x1 - 0.1, straps[1] - 0.085))
                along = (b - a) / np.linalg.norm(b - a)
                turned = lambda p: at((*(a + along * p[0] + np.array((-along[1], along[0])) * p[1]), p[2]))
                part.box((0.03, -0.06, -0.01), (float(np.linalg.norm(b - a)) - 0.03, 0.06, ledge - 0.004), at=turned, key="door-brace", chamfer=0.008, grain="x")
            for y in straps:
                reach = x0 + 0.8 * leaf["width"]
                part.prism([(x0, y - 0.034), (reach - 0.06, y - 0.02), (reach, y), (reach - 0.06, y + 0.02), (x0, y + 0.034)], -0.004, ledge + 0.008, "iron", key="strap", at=at)
                for n in range(6):
                    x = x0 + 0.05 + (reach - x0 - 0.14) * n / 5
                    part.box((x - 0.011, y - 0.011, ledge), (x + 0.011, y + 0.011, ledge + 0.014), "iron", at=at, chamfer=0.005)
            part.box((grip[0] - 0.032, grip[1] - 0.10, -0.004), (grip[0] + 0.032, grip[1] + 0.20, 0.006), "iron", at=at, chamfer=0.004)
            part.box((grip[0] - 0.007, grip[1] - 0.075, 0.004), (grip[0] + 0.007, grip[1] - 0.04, 0.0075), "dark", at=at, chamfer=0.001)
        # The pull stands as far out as the ring handles did, so the leaf keeps its box.
        out = 0.05 + 0.035 * math.sin(math.radians(72))
        for y in (grip[1] - 0.02, grip[1] + 0.14):
            part.box((grip[0] - 0.011, y - 0.011, 0.0), (grip[0] + 0.011, y + 0.011, out - 0.02), "iron", at=at, skip=("z-", "z+"), chamfer=0.004)
        part.box((grip[0] - 0.013, grip[1] - 0.04, out - 0.022), (grip[0] + 0.013, grip[1] + 0.16, out), "iron", at=at, chamfer=0.006)


# The parts that are one object: their node and their builder.
SINGLE = {"roof": ("inn.roof", roof), "ceiling": ("inn.ceiling", ceiling), "door": ("inn.door", door)}


# ---------------------------------------------------------------- the furniture, each item about the middle of its foot

def counter(part, width, depth, height, key, front):
    """A panelled bar counter: board panels in a frame under a thick plank top. ``front`` are its panelled sides."""
    w, d, top = width / 2, depth / 2, 0.055
    part.box((-w + 0.05, 0.09, -d + 0.05), (w - 0.05, height - top, d - 0.05), tone=BOARD, key=key, skip=("y-", "y+"), source=False)
    part.box((-w + 0.03, 0, -d + 0.03), (w - 0.03, 0.1, d - 0.03), tone=TIMBER, key=(key, "foot"), skip=("y-",), chamfer=0.012, wear=lambda p: 0.8)
    across, grain = ("z", "x") if width >= depth else ("x", "z")
    part.boards((-w, height - top, -d), (w, height, d), across, 3, grain=grain, tone=TOP, key=(key, "top"), chamfer=0.01, gap=0.003,
                wear=lambda p: between(0.88, 1.1, key, "ring", round(p[0], 1), round(p[2], 1)))
    if not part.source:
        return
    part.box((-w + 0.07, 0.05, -d + 0.07), (w - 0.07, height - top, d - 0.07), "dark")
    low, high = 0.09, height - top
    faces = {"z+": (w, lambda p: (p[0], p[1], d - 0.05 + p[2])), "z-": (w, lambda p: (p[0], p[1], -d + 0.05 - p[2])),
             "x+": (d, lambda p: (w - 0.05 + p[2], p[1], p[0])), "x-": (d, lambda p: (-w + 0.05 - p[2], p[1], p[0]))}
    for name, (half, at) in faces.items():
        half -= 0.05
        count = max(1, round(2 * half / 0.62))
        stops = np.linspace(-half, half, count + 1)
        for s in stops:
            a, b = max(-half, s - 0.045), min(half, s + 0.045)
            part.box((a, low, -0.03), (b, high, 0.0), at=at, key=(key, name, "stile", round(float(s), 3)), chamfer=0.006)
        for y0, y1 in ((low, low + 0.09), (high - 0.11, high)):
            part.box((-half, y0, -0.03), (half, y1, -0.001), at=at, key=(key, name, "rail", y0), chamfer=0.006)
        for n, (a, b) in enumerate(zip(stops, stops[1:])):
            part.boards((a + 0.04, low + 0.05, -0.04), (b - 0.04, high - 0.06, -0.016 if name in front else -0.012), "x", 3, grain="y", tone=BOARD, key=(key, name, n), at=at, back=False)


# What stands on the back shelf: each vessel's rows of (radius, height), its material and its tone; then the shelves.
VESSELS = {
    "bottle": (((0.05, 0.0), (0.055, 0.15), (0.02, 0.22), (0.02, 0.29)), "glass", (0.13, 0.22, 0.13)),
    "flask": (((0.045, 0.0), (0.085, 0.07), (0.03, 0.17), (0.03, 0.23)), "glass", (0.30, 0.17, 0.08)),
    "jug": (((0.06, 0.0), (0.095, 0.10), (0.05, 0.21), (0.062, 0.25)), "clay", (0.52, 0.34, 0.22)),
    "crock": (((0.075, 0.0), (0.095, 0.05), (0.095, 0.17), (0.08, 0.20)), "clay", (0.66, 0.60, 0.50)),
    "tankard": (((0.055, 0.0), (0.048, 0.14)), "oak", (0.50, 0.37, 0.24)),
}
STOCK = ((1.44, ("jug", "tankard", "tankard", "tankard", "crock", "bottle", "bottle", "jug", "crock")), (1.89, ("bottle", "flask", "bottle", "crock", "flask", "bottle", "jug", "bottle")))


def back_shelf(part, width, depth, height):
    """A dresser: doors below, a boarded back and two shelves of vessels under a cornice."""
    w, d, base = width / 2, depth / 2, 0.9
    part.box((-w, 0, -d), (w, base - 0.04, d - 0.02), tone=BOARD, skip=("y-", "y+", "z-"), source=False)
    part.box((-w, base - 0.04, -d), (w, base, d), tone=TOP, key="shelf-top", skip=("z-",), chamfer=0.008)
    part.boards((-w + 0.05, base, -d), (w - 0.05, height - 0.05, -d + 0.021), "x", 20, grain="y", tone=times(DADO, 0.85), key="shelf-back",
                skip=[side for side in SIDES if side != "z+"])
    for x in (-w, w - 0.05):
        part.box((x, base, -d), (x + 0.05, height - 0.05, d - 0.03), key=("shelf-side", x), skip=("y-", "y+", "z-"), chamfer=0.006)
    for n, y in enumerate((1.4, 1.85)):
        part.box((-w + 0.05, y, -d + 0.02), (w - 0.05, y + 0.04, d - 0.04), key=("shelf", n), tone=BOARD, skip=("x-", "x+", "z-"), chamfer=0.005)
    part.box((-w, height - 0.05, -d), (w, height, d), key="cornice", skip=("z-",), chamfer=0.012)
    if part.source:
        part.box((-w + 0.02, 0, -d + 0.02), (w - 0.02, base - 0.04, d - 0.05), "dark")
        for x in (-w, w):
            sign = 1 if x > 0 else -1
            part.boards((min(x, x - sign * 0.03), 0, -d), (max(x, x - sign * 0.03), base - 0.04, d - 0.02), "z", 2, grain="y", tone=BOARD, key=("shelf-end", x))
        part.box((-w, 0, d - 0.06), (w, 0.1, d - 0.02), key="shelf-foot", chamfer=0.006)
        stops = np.linspace(-w, w, 7)
        for n, (a, b) in enumerate(zip(stops, stops[1:])):
            part.box((a - 0.04 if n else a, 0.1, d - 0.06), (a + 0.04, base - 0.04, d - 0.022), key=("shelf-stile", n), chamfer=0.005)
            part.boards((a + 0.045, 0.12, d - 0.055), (b - 0.045, base - 0.06, d - 0.02), "x", 3, grain="y", tone=BOARD, key=("shelf-door", n))
            knob = b - 0.1 if n % 2 == 0 else a + 0.1
            part.box((knob - 0.014, 0.5, d - 0.03), (knob + 0.014, 0.56, d - 0.004), "iron", chamfer=0.005)
    for shelf, (y, names) in enumerate(STOCK):
        for n, name in enumerate(names):
            rows, kind, tone = VESSELS[name]
            x = -w + 0.28 + (width - 0.56) * (n + between(-0.18, 0.18, "stock", shelf, n)) / (len(names) - 1)
            tone = times(tone, between(0.8, 1.2, "stock", shelf, n, "tone"))
            part.lathe((x, -0.01 + between(-0.02, 0.02, "stock", shelf, n, "z")), [(r, y + h) for r, h in rows], 6, kind, tone=tone, key=(name, shelf, n), caps=(False, True))


def table(part, width, depth, height):
    """A trestle table: a plank top on two braced trestles, a stretcher wedged through them."""
    w, d, top = width / 2, depth / 2, 0.06
    part.boards((-w, height - top, -d), (w, height, d), "z", 4, grain="x", tone=TOP, key="table-top", chamfer=0.009, gap=0.004,
                wear=lambda p: between(0.86, 1.08, "table-ring", round(p[0], 1), round(p[2], 1)))
    for sign in (-1, 1):
        x = sign * (w - 0.24)
        part.box((x - 0.045, 0, -d + 0.08), (x + 0.045, 0.085, d - 0.08), key=("table-foot", sign), skip=("y-",), chamfer=0.014, wear=lambda p: 0.82)
        part.box((x - 0.045, height - top - 0.08, -d + 0.1), (x + 0.045, height - top, d - 0.1), key=("table-head", sign), skip=("y+",), chamfer=0.014)
        part.box((x - 0.035, 0.085, -0.13), (x + 0.035, height - top - 0.08, 0.13), key=("table-post", sign), skip=("y-", "y+"), chamfer=0.012)
    part.box((-w + 0.14, 0.3, -0.03), (w - 0.14, 0.4, 0.03), key="table-stretcher", chamfer=0.01)
    if part.source:
        for sign in (-1, 1):
            part.box((sign * (w - 0.185) - 0.012, 0.27, -0.012), (sign * (w - 0.185) + 0.012, 0.43, 0.012), key=("wedge", sign), chamfer=0.004)


def leg(part, foot, head, low, high, key, tone=TIMBER, caps=()):
    """A square leg from ``foot`` to ``head``, ``low`` thick at the floor and ``high`` at the top."""
    foot, head = np.array(foot, dtype=float), np.array(head, dtype=float)
    rise = head[1] - foot[1]
    def at(p):
        t = p[1] / rise
        middle, thick = foot + (head - foot) * t, low + (high - low) * t
        return (middle[0] + p[0] * thick, foot[1] + p[1], middle[2] + p[2] * thick)
    if part.source:
        c = 0.12
        ring = [(-0.5, -0.5 + c), (-0.5, 0.5 - c), (-0.5 + c, 0.5), (0.5 - c, 0.5), (0.5, 0.5 - c), (0.5, -0.5 + c), (0.5 - c, -0.5), (-0.5 + c, -0.5)]
        cell, start, tint = G["OAKS"][int(rnd(key, "cell") * 3)], rnd(key, "v"), part.oak(tone, key)
        for k in range(8):
            a, b = ring[k], ring[(k + 1) % 8]
            uvs = [G["timber_uv"](cell, u, start + v / 2) for u, v in ((k * 0.1, 0), (k * 0.1 + 0.1, 0), (k * 0.1 + 0.1, rise), (k * 0.1, rise))]
            part.polygon([(a[0], 0, a[1]), (b[0], 0, b[1]), (b[0], rise, b[1]), (a[0], rise, a[1])], (a[0] + b[0], 0, a[1] + b[1]), "oak", [times(tint, 0.8), times(tint, 0.8), tint, tint], uvs, at=at)
        part.polygon([(a[0], rise, a[1]) for a in ring], (0, 1, 0), "oak", tint, [G["timber_uv"]("end", 0.5 + a[0] * 0.2, 0.5 + a[1] * 0.2) for a in ring], at=at)
        return
    part.box((-0.5, 0, -0.5), (0.5, rise, 0.5), at=at, skip=("y-",) if "top" in caps else ("y-", "y+"))


def chair(part, width, depth, seat, back):
    """A ladder-back chair whose back posts lean, facing +Z."""
    w, d = width / 2, depth / 2
    part.weight = 1.7
    for sign in (-1, 1):
        x = sign * (w - 0.035)
        leg(part, (x, 0, d - 0.035), (x, seat - 0.035, d - 0.05), 0.042, 0.05, ("chair-front", sign))
        leg(part, (x, 0, -d + 0.06), (x, seat, -d + 0.075), 0.042, 0.05, ("chair-back", sign))
        leg(part, (x, seat, -d + 0.075), (x, back, -d + 0.022), 0.05, 0.04, ("chair-post", sign), caps=("top",))
        part.box((x - 0.014, 0.15, -d + 0.08), (x + 0.014, 0.19, d - 0.06), key=("chair-side", sign), skip=("z-", "z+"), chamfer=0.006)
    part.boards((-w, seat - 0.035, -d + 0.05), (w, seat, d), "x", 2, grain="z", tone=TOP, key="chair-seat", chamfer=0.01, gap=0.003,
                wear=lambda p: 0.94 + 0.16 * (1 - smoothstep(0.05, 0.2, abs(p[0]))))
    part.box((-w + 0.05, 0.26, d - 0.056), (w - 0.05, 0.3, d - 0.028), key="chair-rung", skip=("x-", "x+"), chamfer=0.006)
    for n, (y, h) in enumerate(((0.62, 0.075), (0.80, 0.10))):
        z = -d + 0.075 - 0.053 * (y + h / 2 - seat) / (back - seat)
        part.box((-w + 0.05, y, z - 0.011), (w - 0.05, y + h, z + 0.011), key=("chair-slat", n), tone=BOARD, skip=("x-", "x+"), chamfer=0.006)
    part.weight = 1.0


def stool(part, radius, height):
    """A bar stool: a round seat on four splayed legs and a ring of stretchers to rest a boot on."""
    part.weight = 1.7
    part.lathe((0, 0), [(radius * 0.93, height - 0.045), (radius * 0.965, height)], 10, tone=TOP, key="stool-seat", flat=True)
    legs = [(sx, sz) for sx, sz in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
    for n, (sx, sz) in enumerate(legs):
        leg(part, (sx * 0.155, 0, sz * 0.155), (sx * 0.085, height - 0.045, sz * 0.085), 0.045, 0.045, ("stool-leg", n))
        reach = 0.155 - 0.07 * 0.25 / height
        lo, hi = ((-reach, 0.24, sz * reach - 0.014), (reach, 0.275, sz * reach + 0.014)) if n % 2 == 0 else ((sx * reach - 0.014, 0.24, -reach), (sx * reach + 0.014, 0.275, reach))
        part.box(lo, hi, key=("stool-rung", n), skip=("x-", "x+") if n % 2 == 0 else ("z-", "z+"), chamfer=0.006)
    part.weight = 1.0


def barrel(part, radius, height):
    """A coopered barrel: bellied staves, iron hoops and a head let in below the chime."""
    r = lambda t: radius * (0.80 + 0.165 * math.sin(math.pi * t))
    levels = (0.0, 0.22, 0.5, 0.78, 1.0) if not part.source else [n / 24 for n in range(25)]
    rim = r(1) - 0.028
    part.lathe((0, 0), [(r(t), height * t) for t in levels], 12, tone=STAVE, key="stave", staves=22, caps=(False, False))
    part.lathe((0, 0), [(r(1), height), (rim, height - 0.002), (rim, height - 0.035)], 12, tone=STAVE, key="chime", caps=(False, False), flat=True)
    if not part.source:
        part.lathe((0, 0), [(rim, height - 0.036), (rim - 0.0005, height - 0.035)], 12, caps=(False, True))
        return
    part.lathe((0, 0), [(rim, height - 0.05), (rim, height - 0.036)], 12, tone=STAVE, key="barrel-head", caps=(False, True))
    for x in (-0.6 * rim, -0.2 * rim, 0.22 * rim, 0.62 * rim):  # the joints between the head's boards
        z = math.sqrt(rim * rim - x * x) - 0.004
        part.box((x - 0.0025, height - 0.05, -z), (x + 0.0025, height - 0.0355, z), "dark", chamfer=0.0005)
    for t in (0.05, 0.2, 0.36, 0.64, 0.8, 0.95):
        half = 0.021
        part.lathe((0, 0), [(r(t - half / height) + 0.0005, height * t - half), (r(t - half / height) + 0.006, height * t - half + 0.001), (r(t + half / height) + 0.006, height * t + half - 0.001), (r(t + half / height) + 0.0005, height * t + half)],
                   24, "iron", key=("hoop", t), caps=(False, False))


def hearth(part, width, depth, height, ceiling):
    """The great hearth against the wall at -Z, built in its own frame and turned: two stone jambs, an oak mantel over an
    open fire, and the breast to the ceiling."""
    w, d, jamb = width / 2, depth, 0.42
    masonry = lambda lo, hi, key, skip, sizes=(0.24, 0.45), rows=0.2: laid(part, lo, hi, key, skip, sizes, rows)
    for sign in (-1, 1):
        a, b = sorted((sign * w, sign * (w - jamb)))
        masonry((a, 0, 0), (b, height, d), ("jamb", sign), ("z-", "y-", "y+"))
    masonry((-w + jamb, 0.92, 0), (w - jamb, height, d - 0.02), "lintel", ("z-", "x-", "x+", "y+"), (0.2, 0.26), 0.33)
    # The firebox: a sooted back and slab, a bed of ash, two dogs and three logs.
    part.rect((-w + jamb, 0, 0.06), (w - jamb, 0.92, 0.06), "z", 1, "soot")
    part.rect((-w + jamb, 0.03, 0.0), (w - jamb, 0.03, d), "y", 1, "ash", step=0.2, tint=lambda p: 1.1 - 1.3 * max(0.0, 0.45 - p[2]))
    part.rect((-w + jamb, 0.0, d), (w - jamb, 0.03, d), "z", 1, "stone", tone=STONE)
    for n, (y, z, r, x0, x1) in enumerate(((0.10, 0.2, 0.065, -0.43, 0.40), (0.10, 0.36, 0.055, -0.38, 0.44), (0.20, 0.28, 0.055, -0.36, 0.36))):
        turned = lambda p, y=y, z=z, x0=x0: (x0 + p[1], y + p[0], z + p[2])
        part.lathe((0, 0), [(r, 0), (r, x1 - x0)], 6, tone=(0.20, 0.15, 0.11), key=("log", n), at=turned)
    part.box((-w - 0.1, height, 0), (w + 0.1, height + 0.12, d + 0.1), key="mantel", skip=("z-",), chamfer=0.02, tone=times(TIMBER, 0.92))
    masonry((-w + 0.2, height + 0.12, 0), (w - 0.2, ceiling, 0.45), "breast", ("z-", "y-"))


def laid(part, lo, hi, key, skip, sizes, rows):
    """A block of masonry: one box, and in the source coursed stones over mortar, whole at the corners."""
    part.box(lo, hi, "stone", skip=skip, source=False)
    if not part.source:
        return
    part.box(np.array(lo) + 0.012, np.array(hi) - 0.012, "mortar", chamfer=0.004)
    courses = max(1, round((hi[1] - lo[1]) / rows))
    warm = lambda p: 1 - 0.45 * smoothstep(0.75, 0.2, abs(p[0])) * smoothstep(1.7, 0.6, p[1])
    for c in range(courses):
        y0, y1 = lo[1] + (hi[1] - lo[1]) * c / courses, lo[1] + (hi[1] - lo[1]) * (c + 1) / courses
        x, n = lo[0], 0
        while x < hi[0] - 1e-6:
            e = x + between(*sizes, key, c, n) * (0.7 if n == 0 and c % 2 else 1.0)
            e = hi[0] if hi[0] - e < sizes[0] * 0.7 else e
            bulge = between(-0.004, 0.004, key, c, n, "bulge")
            part.box((x + (0.005 if n else 0), y0 + 0.005, lo[2]), (e - (0.005 if e < hi[0] else 0), y1 - 0.005, hi[2] + bulge), "stone", tone=STONE, key=(key, c, n), chamfer=0.016, wear=warm, grain="x", spread=0.2)
            x, n = e, n + 1


def items():
    """Every furniture node: ``(name, model, place, quarter turns)``. Models repeat; a node is a place for one."""
    ix, iz = L["IX"], L["IZ"]
    placed = []
    middle = lambda lo, hi: ((lo[0] + hi[0]) / 2, (lo[2] + hi[2]) / 2)
    for name, lo, hi in L["ITEMS"]:
        kind = name.split(".")[0]
        model = name if kind in ("bar-counter", "back-shelf", "hearth") else kind
        x, z = middle(lo, hi)
        turn = 0
        if kind == "chair":
            turn = 0 if L["FACING"][name] > 0 else 2
        elif kind == "hearth":
            x, turn = lo[0], 1
        elif kind == "barrel":
            turn = int(name.split(".")[1]) % 4
        placed.append((name, model, (x, z), turn))
    return placed


def models():
    """The builder of each furniture model, from the size of its collider."""
    size = {name: tuple(b - a for a, b in zip(lo, hi)) for name, lo, hi in L["ITEMS"]}
    w, h, d = size["table.1"]
    c = size["chair.1.1"]
    s = size["stool.1"]
    b = size["barrel.1"]
    return {
        "bar-counter.1": lambda p: counter(p, size["bar-counter.1"][0], size["bar-counter.1"][2], size["bar-counter.1"][1], "counter-1", ("z+", "x+")),
        "bar-counter.2": lambda p: counter(p, size["bar-counter.2"][0], size["bar-counter.2"][2], size["bar-counter.2"][1], "counter-2", ("x-", "z+", "x+")),
        "back-shelf": lambda p: back_shelf(p, size["back-shelf"][0], size["back-shelf"][2], size["back-shelf"][1]),
        "table": lambda p: table(p, w, d, h),
        "chair": lambda p: chair(p, c[0], c[2], L["SEAT"], c[1]),
        "stool": lambda p: stool(p, s[0] / 2, s[1]),
        "barrel": lambda p: barrel(p, b[0] / 2, b[1]),
        "hearth": lambda p: hearth(p, size["hearth"][2], size["hearth"][0], size["hearth"][1], L["CEILING_Y"]),
    }


SPACING = 8.0  # metres between the models while they share one bake, far past any ray


# ---------------------------------------------------------------- the bake

def unwrap(obj, size):
    """Unique UVs at one texel density, times each face's ``weight``: smart-projected islands, packed."""
    data = obj.data
    data.uv_layers.active = data.uv_layers.new(name="UVMap")
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.smart_project(angle_limit=math.radians(40), margin_method="FRACTION", island_margin=MARGIN / size, area_weight=0.0, scale_to_bounds=False)
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.average_islands_scale()
    bpy.ops.object.mode_set(mode="OBJECT")
    # Every island lies in faces of one weight, so scaling its corners about the origin scales it whole.
    weights = np.empty(len(data.polygons), dtype=np.float32)
    data.attributes["weight"].data.foreach_get("value", weights)
    counts = np.empty(len(data.polygons), dtype=np.int32)
    data.polygons.foreach_get("loop_total", counts)
    uvs = np.empty(len(data.loops) * 2, dtype=np.float32)
    data.uv_layers.active.data.foreach_get("uv", uvs)
    uvs = uvs.reshape(-1, 2) * np.repeat(weights, counts)[:, None]
    data.uv_layers.active.data.foreach_set("uv", uvs.ravel())
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.pack_islands(margin_method="FRACTION", margin=MARGIN / size, rotate=True, rotate_method="AXIS_ALIGNED", shape_method="AABB")
    bpy.ops.object.mode_set(mode="OBJECT")
    data.attributes.remove(data.attributes["weight"])


def shaded(images, size):
    """Darken the colour map by part of the occlusion, and halve the data maps."""
    read = lambda image: np.array(image.pixels[:], dtype=np.float32).reshape(size, size, 4)
    colour, orm = read(images["colour"]), read(images["orm"])
    colour[..., :3] *= (1 - CAVITY + CAVITY * orm[..., :1])
    images["colour"].pixels.foreach_set(colour.ravel())
    for kind in ("normal", "orm"):
        images[kind].scale(size // DATA_SHARE, size // DATA_SHARE)


def bake(name, game, source, lod_bake):
    """Bake ``source`` onto ``game`` in place; the part's one material holds the maps."""
    size = SIZES[name]
    unwrap(game, size)
    material = bpy.data.materials.new(f"{MATERIAL}-{name}")
    material.use_nodes = True
    game.data.materials.clear()
    game.data.materials.append(material)
    # The bake measures its cage along the mesh's normals, which here cross rooms and reveals: the parts' own is known.
    lod_bake["reach"] = lambda low, highs: (CAGE, REACH)
    low, images, observations = lod_bake["bake_level"]([game], [source], size, SAMPLES, MARGIN, True, channel="keep")
    shaded(images, size)
    material["normalMapSpace"] = "object"  # glTF has no field for it: exported as the material's extras
    material.use_backface_culling = True
    for kind, image in images.items():
        image.name = f"{MATERIAL}-{name}-{kind}"
    low.data.set_sharp_from_angle(angle=SHARP)
    return low, observations


def split(obj, name, chosen, collection, offset=(0.0, 0.0)):
    """The faces of ``obj`` whose index is in ``chosen`` as an object of their own, moved back by ``offset`` (x, z)."""
    import bmesh
    data = obj.data.copy()
    bm = bmesh.new()
    bm.from_mesh(data)
    bm.faces.ensure_lookup_table()
    bmesh.ops.delete(bm, geom=[f for f in bm.faces if f.index not in chosen], context="FACES")
    for v in bm.verts:
        v.co.x -= offset[0]
        v.co.y += offset[1]
    bm.to_mesh(data)
    bm.free()
    data.name = name
    part = bpy.data.objects.new(name, data)
    collection.objects.link(part)
    return part


def build(name, collection, wood, lod_bake=None, detail=False):
    """One of the inn's drawn parts (``SIZES``) as objects in ``collection``, baked when ``lod_bake`` is given. Without it, the
    bare game mesh, or with ``detail`` its source. Returns the objects and the observations."""
    pair, ranges = [], []
    for source in (False, True) if lod_bake else (detail,):
        part = Part(source)
        if name == "shell":
            cut = shell(part)
            if not source:
                ranges = [("inn.walls", 0, cut), ("inn.floor", cut, len(part.faces))]
        elif name in SINGLE:
            node, make = SINGLE[name]
            make(part)
            if not source:
                ranges = [(node, 0, len(part.faces))]
        else:
            for index, (model, make) in enumerate(models().items()):
                start = len(part.faces)
                part.place = lambda p, shift=index * SPACING: (p[0] + shift, p[1], p[2])
                make(part)
                if not source:
                    ranges.append((model, start, len(part.faces)))
        pair.append(part)
    if lod_bake is None:
        return [pair[0].object(f"{MATERIAL}-{name}", collection, wood)], {}
    game, source = pair
    low, high = game.object(name, collection, wood), source.object(f"{name}-source", collection, wood)
    triangles = sum(len(face) - 2 for face in source.faces)
    low, observations = bake(name, low, high, lod_bake)
    bpy.data.objects.remove(high)
    objects = []
    if len(low.data.polygons) != len(game.faces):
        raise ValueError("the bake changed the inn's faces")
    for index, (label, start, end) in enumerate(ranges):
        shift = index * SPACING if name == "furniture" else 0.0
        objects.append(split(low, label, set(range(start, end)), collection, (shift, 0.0)))
    bpy.data.objects.remove(low)
    if name == "furniture":
        made = {obj.name: obj for obj in objects}
        objects = []
        for item, model, (x, z), turn in items():
            node = bpy.data.objects.new(f"{item}-node", made[model].data)
            node.location = G["C"]["to_blender"]((x, 0.0, z))
            node.rotation_euler = (0.0, 0.0, turn * math.pi / 2)
            collection.objects.link(node)
            objects.append((item, node))
        for obj in made.values():
            bpy.data.objects.remove(obj)
        for item, node in objects:
            node.name = item
        objects = [node for _, node in objects]
    return objects, {"source": {"triangles": triangles}, "bake": observations}
