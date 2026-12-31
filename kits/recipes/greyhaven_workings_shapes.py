"""What the workings of Greyhaven are built of (kits/greyhaven-workings.md): beams, boards, staves, cloth, rough stone, chains.

``shapes(Base)`` makes the piece class over the crypt halls' ``Piece`` (``crypt_halls.py``), whose boxes, lathes and rods it
borrows. Points are given as glTF has them: +Y up, a piece's front along +Z, metres. Every face also gets a picture coordinate in
metres, V along the grain, so that a plank's grain runs with the plank.
"""
import math

import bmesh
from mathutils import Matrix, Vector


def G(x, y, z):
    """A glTF point in Blender's frame."""
    return Vector((x, -z, y))


def place(c=(0, 0, 0), turn=0, tilt=0, roll=0):
    """At ``c``, turned about the vertical, tilted about the piece's X and rolled about its Z, degrees."""
    return (Matrix.Translation(G(*c)) @ Matrix.Rotation(math.radians(turn), 4, "Z") @ Matrix.Rotation(math.radians(tilt), 4, "X")
            @ Matrix.Rotation(math.radians(roll), 4, "Y"))


def shapes(Base):
    class Work(Base):
        def __init__(self, name, seed=0):
            super().__init__(name, seed)
            self.uv = self.bm.loops.layers.uv.new("UVMap")
            self.frames = [Matrix()]

        def finish(self):
            """As the halls', but what a player may turn over keeps its underside."""
            name, self.name = self.name, f"work/{self.name}"
            obj = super().finish()
            # Every closed shape faces outwards: the operator that sees to it is misled by a cloth that ends in a point.
            bm = bmesh.new()
            bm.from_mesh(obj.data)
            left = set(bm.faces)
            while left:
                island, edge = set(), [left.pop()]
                while edge:
                    face = edge.pop()
                    island.add(face)
                    for near in (f for e in face.edges for f in e.link_faces if f in left):
                        left.discard(near)
                        edge.append(near)
                if any(len(e.link_faces) != 2 for f in island for e in f.edges):
                    continue
                volume = 0
                for face in island:
                    a, *rest = (v.co for v in face.verts)
                    volume += sum(a.dot(b.cross(c)) for b, c in zip(rest, rest[1:]))
                if volume < 0:
                    bmesh.ops.reverse_faces(bm, faces=list(island))
            bm.to_mesh(obj.data)
            bm.free()
            self.name = obj.name = obj.data.name = name
            return obj

        # ---- frames: shapes made inside ``with p.moved(M)`` stand in that frame.
        def moved(self, matrix):
            work = self

            class Frame:
                def __enter__(self):
                    work.frames.append(work.frames[-1] @ matrix)

                def __exit__(self, *_):
                    work.frames.pop()
            return Frame()

        def lay(self, faces, axis, origin=None, wrap=None):
            """Picture coordinates: V along ``axis``, U across it, from a place of its own."""
            r, axis = self.random, axis.normalized()
            shift = Vector((r.randint(0, 6) / 7 * 1.9 + .136, r.uniform(0, 1.9)))
            for face in faces:
                side = face.normal.cross(axis)
                if side.length < .35:
                    # An end: its rings are the grain cut across.
                    up = Vector((0, 0, 1)) if abs(axis.z) < .8 else Vector((1, 0, 0))
                    side = axis.cross(up).normalized()
                    along = axis.cross(side)
                else:
                    side.normalize()
                    along = axis
                for loop in face.loops:
                    co = loop.vert.co if origin is None else loop.vert.co - origin
                    across = co.dot(side) if wrap is None or face.normal.cross(axis).length < .35 else wrap(co)
                    loop[self.uv].uv = (across + shift.x, co.dot(along) + shift.y)

        def _new(self, before):
            return [v for v in self.bm.verts if v not in before]

        def block(self, c, h, paint, turn=0, tilt=0, roll=0, bevel=0, rough=0, chips=0, shade=None, grain=None):
            """A box about ``c`` with half extents ``h``; ``rough`` pulls its corners in."""
            before = set(self.bm.verts)
            M = self.frames[-1] @ place(c, turn, tilt, roll)
            self.box((-h[0], -h[2], -h[1]), (h[0], h[2], h[1]), paint, bevel, rough, chips, shade, M)
            faces = {f for v in self._new(before) for f in v.link_faces}
            for face in faces:
                face.normal_update()
            local = (Vector((1, 0, 0)), Vector((0, 0, 1)), Vector((0, 1, 0)))[grain if grain is not None else max(range(3), key=lambda k: h[k])]
            self.lay(faces, M.to_3x3() @ local, M.translation)
            return faces

        def beam(self, a, b, w, h, paint="timber", spin=0, **more):
            """A squared timber from ``a`` to ``b``, ``w`` wide and ``h`` deep (half sizes)."""
            a, b = Vector(a), Vector(b)
            way = b - a
            flat = math.hypot(way.x, way.z)
            turn = math.degrees(math.atan2(-way.z, way.x)) if flat > 1e-6 else 0
            rise = math.degrees(math.atan2(way.y, flat))
            with self.moved(place(tuple((a + b) / 2), turn)):
                with self.moved(place(roll=-rise)):
                    return self.block((0, 0, 0), (way.length / 2, h, w), paint, tilt=spin, grain=0, **more)

        def pole(self, a, b, radius, paint="bark", sides=6, shade=None, ends=1.0, cap=None):
            """A round thing from ``a`` to ``b``; ``cap`` paints its ends."""
            before = set(self.bm.verts)
            M = self.frames[-1]
            a, b = M @ G(*a), M @ G(*b)
            self.rod(a, b, radius, paint, sides, shade, ends)
            faces = {f for v in self._new(before) for f in v.link_faces}
            way = (b - a).normalized()
            up = Vector((0, 0, 1)) if abs(way.z) < .8 else Vector((1, 0, 0))
            x = way.cross(up).normalized()
            y = way.cross(x)
            for face in faces:
                face.normal_update()
            self.lay(faces, way, a, lambda co: math.atan2((co - a).dot(y), (co - a).dot(x)) * radius if (co - a).length else 0)
            if cap:
                slot = self.slot(cap)
                for face in faces:
                    if abs(face.normal.dot(way)) > .9:
                        face.material_index = slot
            return faces

        def turned(self, c, profile, paint, sides=10, shade=None, matrix=None, soft=True, squash=(1, 1), open=False):
            """[(radius, height)] about the vertical through ``c``; ``open``, a ring without a lid at either end."""
            before = set(self.bm.verts)
            M = self.frames[-1] @ place(c) @ (matrix or Matrix()) @ Matrix.Diagonal((squash[0], squash[1], 1, 1))
            self.lathe(profile, paint, sides, shade, M, soft)
            if open:
                lids = [f for f in {f for v in self._new(before) for f in v.link_faces} if len(f.verts) == sides]
                bmesh.ops.delete(self.bm, geom=lids, context="FACES_ONLY")
            faces = {f for v in self._new(before) for f in v.link_faces}
            for face in faces:
                face.normal_update()
            self.lay(faces, M.to_3x3() @ Vector((0, 0, 1)), M.translation)
            return faces

        def solid(self, rings, paint, shade=None, smooth=True, close=True):
            """Rings of glTF points, each as many, skinned one after another."""
            M, before = self.frames[-1], set(self.bm.verts)
            rows = [[self.bm.verts.new(M @ G(*p)) for p in ring] for ring in rings]
            n = len(rows[0])
            for a, b in zip(rows, rows[1:]):
                for i in range(n):
                    j = (i + 1) % n
                    self.bm.faces.new((a[i], a[j], b[j], b[i]))
            if close:
                self.bm.faces.new(rows[0][::-1])
                self.bm.faces.new(rows[-1])
            faces = self.take(self._new(before), paint, shade)
            for face in faces:
                face.smooth = smooth
                face.normal_update()
            self.lay(faces, M.to_3x3() @ Vector((0, 0, 1)))
            return faces

        def rope(self, points, radius=.014, paint="rope", sides=5, shade=1):
            for a, b in zip(points, points[1:]):
                self.pole(a, b, radius, paint, sides, shade)

        def chain(self, a, b, link=.09, thick=.012):
            """A box for a link, every other one turned."""
            a, b = Vector(a), Vector(b)
            count = max(1, round((b - a).length / link))
            for i in range(count):
                s, t = a.lerp(b, (i - .1) / count), a.lerp(b, (i + 1.1) / count)
                self.beam(s, t, thick * (2.2 if i % 2 else .8), thick * (.8 if i % 2 else 2.2), "iron")

        def rock(self, c, size, paint="stone", sub=2, cuts=8, deep=(.70, .94), rough=.05, turn=None, shade=None, smooth=True):
            """A ball knocked into a stone: ``cuts`` flat breaks and a rough skin, no larger than ``size`` (half extents)."""
            r = self.random
            # What the operator says it made: its subdivision may move the vertices that were there.
            new = bmesh.ops.create_icosphere(self.bm, subdivisions=sub, radius=1)["verts"]
            breaks = []
            for _ in range(cuts):
                way = Vector((r.gauss(0, 1), r.gauss(0, 1), r.gauss(0, 1))).normalized()
                breaks.append((way, r.uniform(*deep)))
            waves = [(Vector((r.gauss(0, 1), r.gauss(0, 1), r.gauss(0, 1))) * 3.2, r.uniform(0, 6)) for _ in range(5)]
            for v in new:
                for way, far in breaks:
                    over = v.co.dot(way) - far
                    if over > 0:
                        v.co -= way * over
                v.co *= 1 + rough * sum(math.sin(v.co.dot(w) + o) for w, o in waves) / 3
            top = [max(abs(v.co[k]) for v in new) for k in range(3)]
            for v in new:
                v.co = Vector((v.co.x / top[0] * size[0], v.co.y / top[1] * size[2], v.co.z / top[2] * size[1]))
            M = self.frames[-1] @ place(c, r.uniform(0, 360) if turn is None else turn)
            faces = self.take(new, paint, shade, M)
            for face in faces:
                face.smooth = smooth
                face.normal_update()
            self.lay(faces, Vector((0, 0, 1)))
            return faces

        def cloth(self, point, columns, rows, paint="canvas", thick=.02, shade=None):
            """``point(u, v)`` over the unit square, a glTF point, seen from both sides; V hangs along the cloth."""
            M, before = self.frames[-1], set(self.bm.verts)
            grid = [[M @ G(*point(i / columns, j / rows)) for i in range(columns + 1)] for j in range(rows + 1)]

            def normal(i, j):
                a = grid[j][min(i + 1, columns)] - grid[j][max(i - 1, 0)]
                b = grid[min(j + 1, rows)][i] - grid[max(j - 1, 0)][i]
                way = a.cross(b)
                return way.normalized() if way.length > 1e-6 else Vector((0, 0, 1))
            sheets = [[[self.bm.verts.new(grid[j][i] + normal(i, j) * thick / 2 * side) for i in range(columns + 1)] for j in range(rows + 1)] for side in (1, -1)]
            front, back = sheets
            where = {}
            for sheet in sheets:
                for j, row in enumerate(sheet):
                    for i, v in enumerate(row):
                        where[v] = (i / columns, j / rows)

            def face(*corners):
                corners = list(dict.fromkeys(corners))
                if len(corners) > 2:
                    self.bm.faces.new(corners)
            for j in range(rows):
                for i in range(columns):
                    face(front[j][i], front[j][i + 1], front[j + 1][i + 1], front[j + 1][i])
                    face(back[j][i], back[j + 1][i], back[j + 1][i + 1], back[j][i + 1])
                face(front[j][0], front[j + 1][0], back[j + 1][0], back[j][0])
                face(front[j][columns], back[j][columns], back[j + 1][columns], front[j + 1][columns])
            for i in range(columns):
                face(front[0][i], back[0][i], back[0][i + 1], front[0][i + 1])
                face(front[rows][i], front[rows][i + 1], back[rows][i + 1], back[rows][i])
            wide = (grid[0][0] - grid[0][columns]).length or 1
            tall = (grid[0][0] - grid[rows][0]).length or 1
            faces = self.take(self._new(before), paint, shade)
            for made in faces:
                made.smooth = True
                made.normal_update()
                for loop in made.loops:
                    u, v = where[loop.vert]
                    loop[self.uv].uv = (u * wide, v * tall)
            return faces

        def stave(self, inner, outer, a0, a1, z0, z1, paint="timber", steps=4, bulge=.05, shade=None, spread=0.0, tip=0.0):
            """One board of a barrel between two angles (from +Z towards +X), its belly ``bulge`` out; ``spread`` leans it out at the top,
            ``tip`` splinters the top slantwise."""
            rings = []
            for k in range(steps + 1):
                t = k / steps
                y = z0 + (z1 - z0) * t
                out = bulge * (math.sin(math.pi * (y + .45) / .9) if -.45 <= y <= .45 else 0) - bulge + spread * t * t
                ring = []
                for radius, angle in ((outer + out, a0), (outer + out, a1), (inner + out, a1), (inner + out, a0)):
                    lift = tip * (1 if angle == a1 else -.4) if k == steps else 0
                    ring.append((radius * math.sin(angle), y + lift, radius * math.cos(angle)))
                rings.append(ring)
            return self.solid(rings, paint, shade, smooth=False)

    return Work
