"""The waterside of a terrain candidate on fine ground (#1598, candidate 3).

terrain_candidate.py runs it when a spec has a `waterside` section, after the coarse channel
stage (channel.py) and with the spec's `fine` blocks. It shapes the 1–2 m fine ground
(fine_ground.py, #1625) under and beside the channels it names, and lays the brook's masonry:

- a **walled reach**: a narrow channel between dry-stone retaining walls whose coping is the
  bank, with stone steps down to the water, abutments under the footbridge, fenced paths on both
  banks and a few riffles, cascades and boulders on its bed;
- a **natural reach**: a narrow bed with banks that rise straight out of the water;
- a **perched reach** (Stillwater's inflow and outlet, which run at the lake's level over lower
  ground): a wet bed between narrow levees whose crest stands just above the surface, so the
  water lies in its ground without walling off the paths beside it.

The masonry is world dressing from asset-tooling's `greyhaven-masonry` kit. It is written as the
candidate's `dressing.json`, which collides through the one collision generator
(`collision.py --candidate`), never as approximated boxes. Nothing here is live content: a
candidate build reads it beside `candidate.bin` (docs/TERRAIN_CANDIDATE.md).

Deterministic: numpy over the fixture's own geometry; variation comes from name hashes.
"""

from __future__ import annotations

import fnmatch
import hashlib
import json
import math
from pathlib import Path

import numpy as np

import fine_ground

LANDSCAPE = Path(__file__).resolve().parents[1] / "landscape.json"

KIT = "greyhaven-masonry.kit."
FENCE = "settlement.props.fence"
# The kit's frame (asset-tooling#915): a wall's origin is on its walkable top at the middle of
# its water face, the water towards +Z; it is WALL_T thick at the top, and its foot runs 30 cm
# below the bed. A flight of steps is a 2 m module in place of a wall, reaching STEPS_BACK into
# the bank; an abutment is PIER_W wide and stands 40 cm proud of the wall line.
WALL_T = 60
STEPS_W = 200
STEP_RISE = 25
STEP_TREAD = 32
STEP_SILL = 36
PIER_W = 300
HEIGHTS = {100: "h10", 150: "h15", 200: "h20"}


def unit(name: str, *keys) -> float:
    """A stable value in [0, 1) from a name and keys."""
    digest = hashlib.sha256(repr((name, keys)).encode()).digest()
    return int.from_bytes(digest[:4], "little") / 2**32


def yaw_of(dx: float, dz: float) -> int:
    """The yaw (65 536 per turn, +Z toward +X) that turns an asset's +Z to `(dx, dz)`."""
    return int(round(math.atan2(dx, dz) / math.tau * 65536)) % 65536


def corner_cut(points, rounds: int = 2) -> np.ndarray:
    """mmorpg_greyhaven::greyhaven_vale::design::corner_cut, open: the drawn course of a water."""
    line = [tuple(map(float, p)) for p in points]
    for _ in range(rounds):
        if len(line) < 3:
            break
        cut = [line[0]]
        for a, b in zip(line, line[1:]):
            cut.append((a[0] * 0.75 + b[0] * 0.25, a[1] * 0.75 + b[1] * 0.25))
            cut.append((a[0] * 0.25 + b[0] * 0.75, a[1] * 0.25 + b[1] * 0.75))
        cut.append(line[-1])
        line = cut
    return np.array(line)


class Course:
    """A water's drawn centre line (cm) with distances along it."""

    def __init__(self, line: np.ndarray):
        keep = np.r_[True, np.hypot(*np.diff(line, axis=0).T) > 1e-6]
        self.line = line[keep]
        self.lengths = np.r_[0.0, np.cumsum(np.hypot(*np.diff(self.line, axis=0).T))]
        self.length = float(self.lengths[-1])

    def at(self, along: float) -> tuple[np.ndarray, np.ndarray]:
        """The point and unit tangent `along` the course."""
        along = min(max(along, 0.0), self.length)
        i = int(np.clip(np.searchsorted(self.lengths, along, side="right") - 1, 0, len(self.line) - 2))
        a, b = self.line[i], self.line[i + 1]
        seg = self.lengths[i + 1] - self.lengths[i]
        t = (along - self.lengths[i]) / seg
        tangent = (b - a) / seg
        return a + (b - a) * t, tangent

    def nearest(self, xs: np.ndarray, zs: np.ndarray):
        """Per point: the distance to the course, the distance along it of the nearest point and
        the side (+1 left of the downstream direction, -1 right)."""
        best = np.full(xs.shape, np.inf)
        along = np.zeros(xs.shape)
        side = np.ones(xs.shape)
        for i, (a, b) in enumerate(zip(self.line, self.line[1:])):
            d = b - a
            length2 = float(d @ d)
            u = np.clip(((xs - a[0]) * d[0] + (zs - a[1]) * d[1]) / length2, 0.0, 1.0)
            px, pz = xs - (a[0] + u * d[0]), zs - (a[1] + u * d[1])
            dist = np.hypot(px, pz)
            closer = dist < best
            best = np.where(closer, dist, best)
            along = np.where(closer, self.lengths[i] + u * math.sqrt(length2), along)
            cross = d[0] * pz - d[1] * px
            side = np.where(closer, np.where(cross >= 0, 1.0, -1.0), side)
        return best, along, side

    def along_of(self, point) -> float:
        _, along, _ = self.nearest(np.array([float(point[0])]), np.array([float(point[1])]))
        return float(along[0])


def water(doc: dict, name: str) -> dict:
    found = [w for w in doc["hydrology"]["waters"] if w["name"] == name]
    if not found:
        raise ValueError(f"waterside: no water {name}")
    return found[0]


def expand_channels(doc: dict, channels: list[dict]) -> list[dict]:
    """The spec's channels, a channel naming `reaches` (a pattern such as `"Hagwater *"`: a
    designed river's volumes, one per reach at its own level, #2088) standing for one channel per
    matching water, in the fixture's order, each marked with the pattern as its `group`."""
    out = []
    for channel in channels:
        pattern = channel.get("reaches")
        if pattern is None:
            out.append(channel)
            continue
        # Only channels: a lake whose name the pattern also matches (Isen Tarn for "Isen *") is
        # not a reach.
        reaches = [w for w in doc["hydrology"]["waters"]
                   if "channel" in w and fnmatch.fnmatchcase(w["name"], pattern)]
        if not reaches:
            raise ValueError(f"waterside: no water matches {pattern}")
        # Each reach at its own waterline half width unless the channel names one.
        out += [{k: v for k, v in channel.items() if k != "reaches"}
                | {"water": w["name"], "group": pattern,
                   "halfWidthM": channel.get("halfWidthM", w["channel"]["halfWidth"] / 100)}
                for w in reaches]
    return out


def course_of(doc: dict, channel: dict) -> Course:
    points = water(doc, channel["water"])["channel"]["points"]
    if channel.get("dropLast"):
        # The brook's last point is under the sink rock; the clients draw it without (#513).
        points = points[:-1]
    return Course(corner_cut(points))


def half_widths(channel: dict, course: Course, along: np.ndarray) -> np.ndarray:
    """The channel's waterline half width (cm) along it: a constant, or the authored bed's
    widths (`bedWidths`, per authored point) scaled and clamped."""
    widths = channel.get("bedWidths")
    if widths is None:
        return np.full(along.shape, channel["halfWidthM"] * 100.0)
    # The village brook's authored bed (content/greyhaven/landscape.json), or a candidate's own
    # course's (world.brook.course, candidate 4): a half width per authored point.
    landscape = json.loads(LANDSCAPE.read_text())
    points = landscape["watercourses"]["village"]
    beds = landscape["villageBed"]
    if channel.get("bed"):
        points, beds = channel["bed"]["points"], channel["bed"]["bed"]
    stations = np.array([course.along_of(p) for p in points])
    values = np.clip(np.array([bed[0] for bed in beds]) * channel["scale"],
                     channel["minM"] * 100, channel["maxM"] * 100)
    order = np.argsort(stations)
    return np.interp(along, stations[order], values[order])


def with_bed(doc: dict, channel: dict) -> dict:
    """The channel with its water's own authored bed, when a candidate moves the water's course
    (`bed` beside its channel points, terrain_candidate.with_world)."""
    found = water(doc, channel["water"])["channel"]
    if "bed" not in found:
        return channel
    return channel | {"bed": {"points": found["points"], "bed": found["bed"]}}


def walled_half(channel: dict, course: Course, along):
    """The walled reach's waterline half width (cm) `along` the course: a constant
    (`walled.halfWidthM`), or one per point (`walled.widths`, `[x, z, metres]`) interpolated
    between them, so a meander narrows and widens."""
    walled = channel["walled"]
    widths = walled.get("widths")
    if not widths:
        return np.full(np.shape(along), walled["halfWidthM"] * 100.0) if np.ndim(along) else walled["halfWidthM"] * 100.0
    stations = np.array([course.along_of(w[:2]) for w in widths])
    values = np.array([w[2] * 100.0 for w in widths])
    order = np.argsort(stations)
    return np.interp(along, stations[order], values[order])


def walled_reach(channel: dict, course: Course) -> tuple[float, float] | None:
    walled = channel.get("walled")
    if not walled:
        return None
    return course.along_of(walled["from"]), course.along_of(walled["to"])


# ------------------------------------------------------------------------------------- masonry

def offset_run(course: Course, a0: float, a1: float, side: float, offset: float, spacing: float = 25.0):
    """Points `offset` cm to one side of the course between `a0` and `a1` along it, every
    `spacing` cm along the course, without the loops an offset makes inside a tight bend."""
    pts, kept_along = [], []
    for along in np.arange(a0, a1 + 1e-6, spacing):
        p, t = course.at(along)
        normal = np.array([-t[1], t[0]]) * side
        q = p + normal * (offset(along) if callable(offset) else offset)
        if pts:
            step = q - pts[-1]
            if step @ t <= 1.0:  # backtracking inside a bend: skip
                continue
        pts.append(q)
        kept_along.append(along)
    return np.array(pts), np.array(kept_along)


def lay_run(points: np.ndarray, start: float, end: float, pieces: list[int]) -> list[tuple]:
    """Chords of `pieces` lengths laid end to end along polyline `points` from arc length
    `start`, the last one ending at `end` or beyond: `(centre, direction, length)`."""
    seg = np.hypot(*np.diff(points, axis=0).T)
    arc = np.r_[0.0, np.cumsum(seg)]

    def point(s):
        s = min(max(s, 0.0), arc[-1])
        i = int(np.clip(np.searchsorted(arc, s, side="right") - 1, 0, len(points) - 2))
        t = (s - arc[i]) / max(seg[i], 1e-9)
        return points[i] + (points[i + 1] - points[i]) * t

    out, s = [], start
    for length in pieces:
        a, b = point(s), point(min(s + length, max(end, s + length)))
        chord = b - a
        n = float(np.hypot(*chord))
        if n < 1:
            break
        out.append(((a + b) / 2, chord / n, length))
        s += length
    return out


def split_lengths(length: float) -> list[int]:
    """2 m pieces, and a 1 m piece where more than a quarter metre remains."""
    twos = int(length // 200)
    rest = length - twos * 200
    return [200] * twos + ([100] if rest > 25 else [])


def layout(doc: dict, ground: np.ndarray, spec: dict) -> dict:
    """The brook's masonry for the spec's walled channel: placements and the ground cuts the
    steps need. `ground` is the candidate's coarse ground (cm) after the channel stage."""
    w = doc["window"]
    cfg = spec["masonry"]
    channel = next(c for c in spec["channels"] if c.get("walled"))
    course = course_of(doc, channel)
    a0, a1 = walled_reach(channel, course)

    def half_at(along: float) -> float:
        return float(walled_half(channel, course, along))

    surface = water(doc, channel["water"])["surface"]
    # The bed at the walls' faces, where a wall's foot stands: the channel's shallow edge.
    bed = surface - channel["edgeM"] * 100
    ids = iter(range(cfg["firstCollider"], cfg["firstCollider"] + 1000))
    placements, cuts, notes = [], [], []

    def coarse_at(x, z):
        fx = (x - w["origin"][0]) / w["step"]
        fz = (z - w["origin"][1]) / w["step"]
        c, r = int(fx), int(fz)
        u, v = fx - c, fz - r
        return float(ground[r, c] * (1 - u) * (1 - v) + ground[r, c + 1] * u * (1 - v)
                     + ground[r + 1, c] * (1 - u) * v + ground[r + 1, c + 1] * u * v)

    def bank_level(along, side):
        """The bank's level beside the wall: the coarse ground 3–6 m out (the path), smoothed."""
        values = []
        for da in (-150, 0, 150):
            p, t = course.at(along + da)
            normal = np.array([-t[1], t[0]]) * side
            for out in (300, 450, 600):
                q = p + normal * out
                values.append(coarse_at(q[0], q[1]))
        level = float(np.median(values))
        return min(max(level, surface + cfg["minCopingAboveSurfaceM"] * 100),
                   surface + cfg["maxCopingAboveSurfaceM"] * 100)

    # What interrupts each side's wall: steps, the footbridge's abutments and the walls' ends.
    gaps = {1.0: [], -1.0: []}
    features = []
    for flight in cfg["steps"]:
        along = course.along_of(flight["at"])
        p, t = course.at(along)
        to = np.array(flight["at"], dtype=float) - p
        side = 1.0 if (t[0] * to[1] - t[1] * to[0]) >= 0 else -1.0
        gaps[side].append((along - STEPS_W / 2, along + STEPS_W / 2))
        features.append(("steps", along, side, flight))
    # Bridges cross along X or Z: an abutment stands square to the bridge where its axis meets
    # each wall's face, and the walls and fences leave room for it.
    for bridge in cfg["bridges"]:
        cx, cz = bridge["at"]
        unit_axis = np.array([1.0, 0.0]) if bridge["alongX"] else np.array([0.0, 1.0])
        ts = np.arange(-600, 601, 2.0)
        px, pz = cx + unit_axis[0] * ts, cz + unit_axis[1] * ts
        d, along_pts, sides = course.nearest(px, pz)
        for side in (1.0, -1.0):
            on_side = np.where(sides == side, np.abs(d - walled_half(channel, course, along_pts)), np.inf)
            i = int(np.argmin(on_side))
            face = np.array([px[i], pz[i]])
            # The abutment's +Z faces the water: back along the axis towards the course.
            facing = -unit_axis * np.sign(ts[i]) if ts[i] != 0 else -unit_axis
            reach = PIER_W / 2 / max(abs(float(np.cross(np.r_[course.at(along_pts[i])[1], 0],
                                                             np.r_[unit_axis, 0])[2])), 0.3)
            gaps[side].append((along_pts[i] - reach, along_pts[i] + reach))
            features.append(("abutment", float(along_pts[i]), side,
                             bridge | {"face": face, "facing": facing}))
        if "asset" in bridge:
            ends = [np.array([cx, cz]) + unit_axis * s * bridge["halfLengthM"] * 100 for s in (-1, 1)]
            # Both ends sink into their banks a little: no lip stands proud of the path.
            foot = min(coarse_at(*end) for end in ends) - 8
            placements.append({
                "id": f"brook-footbridge-{len(placements)}", "asset": bridge["asset"],
                "position": [int(round(cx)), int(round(foot)), int(round(cz))],
                "yaw": 16384 if bridge["alongX"] else 0, "scale": [1000, 1000, 1000],
                "collider": next(ids)})

    level_cache = {}

    def level(along, side):
        key = (round(along / 50), side)
        if key not in level_cache:
            level_cache[key] = bank_level(along, side)
        return level_cache[key]

    def height_name(top):
        need = top - bed
        for h, name in sorted(HEIGHTS.items()):
            if need <= h + 10:
                return name, h
        return "h20", 200

    walls = 0
    fence_runs = []
    for side in (1.0, -1.0):
        face, face_along = offset_run(course, a0, a1, side, half_at)
        if len(face) < 2:
            continue
        arc = np.r_[0.0, np.cumsum(np.hypot(*np.diff(face, axis=0).T))]
        # Runs between gaps, in arc length along the face line.
        cuts_along = sorted(gaps[side])
        runs, cursor = [], face_along[0]
        for g0, g1 in cuts_along:
            if g1 <= cursor or g0 >= face_along[-1]:
                continue
            runs.append((cursor, max(cursor, g0)))
            cursor = max(cursor, g1)
        runs.append((cursor, face_along[-1]))
        for r0, r1 in runs:
            s0 = float(np.interp(r0, face_along, arc))
            s1 = float(np.interp(r1, face_along, arc))
            if s1 - s0 < 60:
                continue
            # Each fence piece collides on its own: a run's one mesh round a bend would bound
            # the bank and the water too (and the spawn grid beside it, candidate 4).
            fence = len(fence_runs)
            fence_runs.append((side, s0, s1))
            fence_pieces = []
            for centre, direction, length in lay_run(face, s0, s1, split_lengths(s1 - s0)):
                # No wall where a way must stay open (the south gate's approach).
                if any(box["min"][0] <= centre[0] <= box["max"][0] and box["min"][1] <= centre[1] <= box["max"][1]
                       for box in cfg.get("clearBoxes", [])):
                    continue
                along_here = course.nearest(np.array([centre[0]]), np.array([centre[1]]))[1][0]
                top = level(along_here, side)
                name, _ = height_name(top)
                water_dir = np.array([direction[1], -direction[0]]) * side * -1
                # The water lies towards the course from the face line.
                p, _ = course.at(along_here)
                if (p - centre) @ water_dir < 0:
                    water_dir = -water_dir
                placements.append({
                    "id": f"brook-wall-{len(placements)}", "asset": f"{KIT}wall-{length // 100}m-{name}",
                    "position": [int(round(centre[0])), int(round(top)), int(round(centre[1]))],
                    "yaw": yaw_of(*water_dir), "scale": [1000, 1000, 1000], "collider": next(ids),
                    "grip": "rock"})
                walls += 1
                # The fence on the coping, set back from the face, along the wall.
                if cfg.get("fences", True) and length == 200:
                    back = centre - water_dir * cfg["fenceBackM"] * 100
                    fence_pieces.append({
                        "id": f"brook-fence-{fence}-{len(fence_pieces)}", "asset": FENCE,
                        "position": [int(round(back[0])), int(round(top)), int(round(back[1]))],
                        # The fence's modules run along their +X: turn it onto the wall.
                        "yaw": int(round(math.atan2(-direction[1], direction[0]) / math.tau * 65536)) % 65536,
                        "scale": [1000, 1000, 1000], "collider": next(ids)})
            placements += fence_pieces

    for kind, along, side, feature in features:
        p, t = course.at(along)
        normal = np.array([-t[1], t[0]]) * side
        top = level(along, side)
        name, h = height_name(top)
        face = p + normal * half_at(along)
        if kind == "steps":
            placements.append({
                "id": f"brook-steps-{len(placements)}", "asset": f"{KIT}steps-{name}",
                "position": [int(round(face[0])), int(round(top)), int(round(face[1]))],
                "yaw": yaw_of(*(-normal)), "scale": [1000, 1000, 1000], "collider": next(ids)})
            flight_back = (round(h / STEP_RISE) - 1) * STEP_TREAD + STEP_SILL
            cuts.append({"kind": "steps", "face": face.tolist(), "normal": normal.tolist(),
                         "tangent": t.tolist(), "top": top, "height": h, "back": flight_back,
                         "half": STEPS_W / 2})
        else:
            face, facing = feature["face"], feature["facing"]
            placements.append({
                "id": f"brook-abutment-{len(placements)}", "asset": f"{KIT}abutment-{name}",
                "position": [int(round(face[0])), int(round(top)), int(round(face[1]))],
                "yaw": yaw_of(*facing), "scale": [1000, 1000, feature.get("seatScale", 1000)],
                "collider": next(ids)})

    # Foundations under the waterside houses, at their (moved) footprints.
    sites = {s["id"]: s for s in doc["sites"] if s["kind"] == "structure"}
    for house in cfg.get("foundations", []):
        site = sites[house["structure"]]
        (x0, z0), (x1, z1) = site["footprint"]
        cx, cz = (x0 + x1) / 2, (z0 + z1) / 2
        ground_line = max(coarse_at(x, z) for x in (x0, x1) for z in (z0, z1))
        placements.append({
            "id": f"brook-foundation-{house['structure']}", "asset": f"{KIT}{house['piece']}",
            "position": [int(round(cx)), int(round(ground_line + house["showM"] * 100)), int(round(cz))],
            "yaw": house["yaw"], "scale": [1000, 1000, 1000], "collider": next(ids)})

    # Bed stones: riffles and cascades across the channel, boulders by the walls.
    for stone in cfg.get("bedStones", []):
        # By its share of the walled reach, or at the course's point nearest `at`.
        along = course.along_of(stone["at"]) if "at" in stone else a0 + stone["alongShare"] * (a1 - a0)
        p, t = course.at(along)
        across = yaw_of(t[0], t[1])  # +Z downstream, so the piece's X lies across the channel
        piece = stone["piece"]
        y = bed + stone.get("raiseM", 0) * 100
        if piece.startswith("cascade"):
            y = surface - stone.get("crestBelowSurfaceM", 0.06) * 100
            cuts.append({"kind": "cascade", "at": p.tolist(), "tangent": t.tolist(), "crest": y,
                         "half": half_at(along)})
        offset = stone.get("acrossM", 0) * 100
        q = p + np.array([-t[1], t[0]]) * offset
        entry = {"id": f"brook-bed-{len(placements)}", "asset": f"{KIT}{piece}",
                 "position": [int(round(q[0])), int(round(y)), int(round(q[1]))],
                 "yaw": (across + int(unit("bed", along) * 4000) - 2000) % 65536,
                 "scale": [1000, 1000, 1000]}
        if not piece.startswith("riffle"):
            entry["collider"] = next(ids)
        placements.append(entry)

    # A sink at the course's end (candidate 4): limestone framing the opening the water runs
    # into, each piece set on the ground where it stands and lifted by `raiseM`, or over the
    # water by `aboveSurfaceM` (the lintel).
    for i, rock in enumerate(cfg.get("sink", [])):
        x, z = rock["at"]
        y = (surface + rock["aboveSurfaceM"] * 100 if "aboveSurfaceM" in rock
             else coarse_at(x, z) + rock.get("raiseM", 0) * 100)
        placements.append({
            "id": f"brook-sink-{i}", "asset": rock["asset"],
            "position": [int(round(x)), int(round(y)), int(round(z))],
            "yaw": rock.get("yaw", 0) % 65536, "scale": [rock.get("scale", 1000)] * 3, "collider": next(ids)})

    notes.append(f"{walls} wall pieces, {len(cfg['steps'])} flights, {2 * len(cfg['bridges'])} abutments, {sum('asset' in b for b in cfg['bridges'])} footbridges, "
                 f"{len(cfg.get('foundations', []))} foundations, {len(cfg.get('bedStones', []))} bed stones")
    return {"placements": placements, "cuts": cuts, "notes": notes,
            "reach": {"fromCm": round(a0), "toCm": round(a1), "halfWidthCm": [round(half_at(a0)), round(half_at(a1))]}}


# ------------------------------------------------------------------------------- the old course

def dry_course(doc: dict, spec: dict, ground: np.ndarray) -> tuple[np.ndarray, dict]:
    """The coarse ground (cm) with a water's old bed filled to the meadow beside it (candidate
    4, `dry`): where a candidate moves the brook, its accepted bed inside the palisade becomes
    ground again. A sample within `reachM` of the old course, inside `box`, at least
    `clearOfNewM` from the new course and outside the keep boxes rises to the median of the
    ground `ringM` from the old course near it (within `nearM`). It is never lowered."""
    cfg = spec.get("dry")
    if not cfg:
        return ground, {}
    w = doc["window"]
    (bx0, bz0), (bx1, bz1) = cfg["box"]
    c0 = int((bx0 - w["origin"][0]) // w["step"]); c1 = int((bx1 - w["origin"][0]) // w["step"]) + 1
    r0 = int((bz0 - w["origin"][1]) // w["step"]); r1 = int((bz1 - w["origin"][1]) // w["step"]) + 1
    cols, rows = np.arange(c0, c1 + 1), np.arange(r0, r1 + 1)
    xs = (w["origin"][0] + cols * w["step"])[None, :] + np.zeros((len(rows), 1))
    zs = (w["origin"][1] + rows * w["step"])[:, None] + np.zeros((1, len(cols)))
    inside = (xs >= bx0) & (xs <= bx1) & (zs >= bz0) & (zs <= bz1)
    for box_ in spec.get("keepBoxes", []):
        (kx0, kz0), (kx1, kz1) = box_["min"], box_["max"]
        inside &= ~((xs >= kx0 - w["step"]) & (xs <= kx1 + w["step"]) & (zs >= kz0 - w["step"]) & (zs <= kz1 + w["step"]))
    old, _, _ = Course(np.array(cfg["points"], dtype=float)).nearest(xs, zs)
    new_channel = next(c for c in spec["channels"] if c["water"] == cfg["water"])
    new, _, _ = course_of(doc, new_channel).nearest(xs, zs)
    clear = new > cfg["clearOfNewM"] * 100
    fill = inside & clear & (old < cfg["reachM"] * 100)
    ring = inside & (new > cfg["clearOfNewM"] * 100 + 200) & (old >= cfg["ringM"][0] * 100) & (old <= cfg["ringM"][1] * 100)
    block = ground[r0:r1 + 1, c0:c1 + 1].astype(float)
    out = ground.copy()
    near = int(cfg.get("nearM", 10) * 100 // w["step"])
    raised = []
    for r, c in zip(*np.nonzero(fill)):
        window = ring[max(r - near, 0):r + near + 1, max(c - near, 0):c + near + 1]
        values = block[max(r - near, 0):r + near + 1, max(c - near, 0):c + near + 1][window]
        if values.size == 0:
            continue
        meadow = float(np.median(values))
        if meadow > block[r, c]:
            out[r0 + r, c0 + c] = int(round(meadow))
            raised.append(meadow - block[r, c])
    return out, {"samples": len(raised), "raisedCm": [round(min(raised)), round(max(raised))] if raised else None}


# ----------------------------------------------------------------------------------- fine ground

def shape_block(doc: dict, spec: dict, cell, cells, subdivision: int, surface: np.ndarray,
                masonry: dict | None) -> tuple[np.ndarray, dict]:
    """The fine surface (cm) of the block `cell` + `cells` after shaping the spec's channels in
    it, from its coarse `surface`, and a report."""
    w = doc["window"]
    step = w["step"] / subdivision
    rows, columns = surface.shape
    x0 = w["origin"][0] + (cell[0] - w["zoneCell"][0]) * w["step"]
    z0 = w["origin"][1] + (cell[1] - w["zoneCell"][1]) * w["step"]
    xs = x0 + np.arange(columns)[None, :] * step + np.zeros((rows, 1))
    zs = z0 + np.arange(rows)[:, None] * step + np.zeros((1, columns))
    out = surface.astype(float).copy()
    keep = kept_footprints(doc, spec, xs, zs)
    for box_ in spec.get("keepBoxes", []):
        # Kept ground (the player spawn grid), with the fine samples of the cells round it.
        (kx0, kz0), (kx1, kz1) = box_["min"], box_["max"]
        grow = w["step"]
        keep |= (xs >= kx0 - grow) & (xs <= kx1 + grow) & (zs >= kz0 - grow) & (zs <= kz1 + grow)
    # The protection rules the channel stage keeps (roads, fords, crossings, pads), at the
    # nearest 4 m sample: a road over a perched stream keeps its ground and its ford.
    ruled = np.zeros(xs.shape, dtype=bool)
    if spec.get("keepRules"):
        rules = np.asarray(doc["layers"]["rules"], dtype=np.int64).reshape(w["rows"], w["columns"])
        bit = {rule["name"]: rule["bit"] for rule in doc["rules"]}
        mask = sum(1 << bit[name] for name in spec["keepRules"])
        c = np.clip(np.rint((xs - w["origin"][0]) / w["step"]).astype(int), 0, w["columns"] - 1)
        r = np.clip(np.rint((zs - w["origin"][1]) / w["step"]).astype(int), 0, w["rows"] - 1)
        ruled = (rules[r, c] & mask) != 0
    report = {"cell": list(cell), "cells": list(cells), "channels": []}
    channels = expand_channels(doc, spec["channels"])
    # The reaches of one river (a `group`) are one water at stepped levels. Each shapes only the
    # ground nearer to it than to the river's other reaches, so a step lies across the channel
    # where two reaches meet instead of round the lower one's end, and no reach raises a bank
    # inside another's channel, which would dam the lower one.
    group_wet: dict[str, np.ndarray] = {}
    group_nearest: dict[str, np.ndarray] = {}
    for channel in channels:
        if "group" in channel:
            d, _, _ = course_of(doc, channel).nearest(xs, zs)
            wet = group_wet.setdefault(channel["group"], np.zeros(xs.shape, dtype=bool))
            wet |= d <= channel["halfWidthM"] * 100
            nearest = group_nearest.setdefault(channel["group"], np.full(xs.shape, np.inf))
            np.minimum(nearest, d, out=nearest)
    for channel in channels:
        channel = with_bed(doc, channel)
        course = course_of(doc, channel)
        d, along, side = course.nearest(xs, zs)
        reach = channel["bank"]["reachM"] * 100
        near = d < reach + 400
        if "group" in channel:
            near &= d <= group_nearest[channel["group"]] + 1.0
        if not near.any():
            continue
        lvl = water(doc, channel["water"])["surface"]
        half = half_widths(channel, course, along)
        walled = walled_reach(channel, course)
        in_walls = np.zeros(d.shape, dtype=bool)
        if walled:
            ramp = 150.0
            in_walls = (along >= walled[0]) & (along <= walled[1])
            between = walled_half(channel, course, along)
            half = np.where(in_walls, between, half)
            # The natural reach narrows into the walls over a short ramp.
            for end in walled:
                blend = np.clip(np.abs(along - end) / ramp, 0, 1)
                at_end = float(walled_half(channel, course, end))
                half = np.where(~in_walls, half * blend + at_end * (1 - blend), half)
        deep = channel["depthM"] * 100
        edge = channel["edgeM"] * 100
        riffle = channel.get("riffle")
        shoal = np.ones(d.shape)
        if riffle:
            wave = riffle["spacingM"] * 100
            phase = unit(channel["water"], "riffle") * math.tau
            shoal = 1 - riffle["amplitude"] * (0.5 + 0.5 * np.cos(math.tau * along / wave + phase))
        t = np.clip(d / half, 0, None)
        depth = edge + (deep * shoal - edge) * np.clip(1 - t ** 2, 0, 1)
        # A ford's core is its bed exactly, raised where the ground lies deeper (candidate 4:
        # where the Westmere Road wades the outlet), so a walker's feet stay on it.
        ford_core = np.zeros(d.shape, dtype=bool)
        for ford in channel.get("shallows", []):
            fd = np.hypot(xs - ford["at"][0], zs - ford["at"][1])
            share = np.clip(2 - 2 * fd / (ford["radiusM"] * 100), 0, 1)
            depth = depth + (np.minimum(depth, ford["depthM"] * 100) - depth) * share
            ford_core |= share >= 1
        bed = lvl - depth
        bank_cfg = channel["bank"]
        # Where the channel runs into a lake, the lake's bowl is the ground.
        for lake_name in channel.get("intoLakes", []):
            lake = water(doc, lake_name)
            (cx, cz), (rx, rz) = lake["centre"], lake["radii"]
            near &= np.hypot((xs - cx) / (rx + 50), (zs - cz) / (rz + 50)) >= 1
        target = out.copy()
        inside = (d <= half) & near
        # Inside a sibling reach of the same river no bank rises.
        siblings = group_wet.get(channel.get("group"), np.zeros(d.shape, dtype=bool))
        # Between walls the bed is exact; elsewhere ground already deeper stays.
        target[inside] = np.where((in_walls | ford_core)[inside], bed[inside], np.minimum(out[inside], bed[inside]))
        past = d - half
        if channel.get("kind") == "perched":
            crest = lvl + bank_cfg["freeboardM"] * 100
            levee = np.where(past <= bank_cfg["crestM"] * 100, crest,
                             crest - (past - bank_cfg["crestM"] * 100) * bank_cfg["outerSlope"])
            lift = (~inside) & ~siblings & near & (past <= reach) & (out < levee)
            # A levee never stands more than `maxRaiseM` over the ground: on a cliff edge it stops.
            target[lift] = np.minimum(levee[lift], out[lift] + bank_cfg.get("maxRaiseM", 1.0) * 100)
        else:
            # Out of the water the bank rises to its top, never higher, and never by more than
            # `maxRaiseM` over the ground it had.
            bank = lvl + np.minimum(bank_cfg["freeboardM"] * 100 + np.clip(past, 0, None) * bank_cfg["rise"],
                                    bank_cfg["topM"] * 100)
            bank = np.minimum(bank, out + bank_cfg["maxRaiseM"] * 100)
            lift = (~inside) & ~siblings & near & (past <= reach) & (out < bank)
            target[lift] = bank[lift]
        if walled:
            wall_t = WALL_T + 10
            behind = in_walls & (past > 0) & (past <= wall_t)
            # Under the wall's body: down from the coping's back to the bed at its face. Hidden.
            target[behind] = bed[behind] + (np.maximum(out[behind], lvl + 40) - 15 - bed[behind]) * (past[behind] / wall_t)
            # Behind the wall the bank is the path: at least its coping level less a little.
            path = in_walls & (past > wall_t) & (past <= reach)
            copings = channel["walled"].get("bankAboveSurfaceM", 0.55) * 100 + lvl
            target[path] = np.maximum(out[path], np.minimum(copings, out[path] + bank_cfg["maxRaiseM"] * 100))
        # Structures keep their ground beside the water. Over a perched stream, whose level stays,
        # a road, ford or crossing keeps its bed (it wades as before) but takes the banks; a
        # lowered stream's bed is cut through them, or the old bed would stand as a step in it.
        # Between the walls the channel is cut through whatever it crosses: the bridges span it.
        # A ford's sill may still raise a crossing's bed (candidate 4: the Westmere Road wades
        # the outlet), never lower it.
        crossing = ruled & inside & ~in_walls & (channel.get("kind") == "perched") & (target <= out)
        kept_here = (keep & ~inside) | crossing
        moved = ~kept_here
        out = np.where(near & moved, target, out)
        report["channels"].append({"water": channel["water"], "samples": int(np.count_nonzero(near & moved)),
                                   "deepestCm": round(float(lvl - out[inside].min())) if inside.any() else None})
    if masonry:
        out = apply_cuts(out, xs, zs, masonry["cuts"])
    return out, report


def kept_footprints(doc: dict, spec: dict, xs: np.ndarray, zs: np.ndarray) -> np.ndarray:
    """Fine samples under a structure that stands on the ground (not a span, not undercut):
    their ground is kept outside a channel's bed."""
    keep = np.zeros(xs.shape, dtype=bool)
    spans = set(spec.get("spans", []))
    margin = spec.get("footprintMarginM", 0.3) * 100
    bx0, bx1, bz0, bz1 = xs.min(), xs.max(), zs.min(), zs.max()
    for site in doc["sites"]:
        if site["kind"] not in ("structure", "mesh") or "footprint" not in site or site["id"] in spans:
            continue
        (x0, z0), (x1, z1) = site["footprint"]
        if x1 + margin < bx0 or x0 - margin > bx1 or z1 + margin < bz0 or z0 - margin > bz1:
            continue
        if (x1 - x0) * (z1 - z0) > spec.get("largeFootprintM2", 400) * 10_000:
            continue
        keep |= (xs >= x0 - margin) & (xs <= x1 + margin) & (zs >= z0 - margin) & (zs <= z1 + margin)
    return keep


def apply_cuts(out: np.ndarray, xs: np.ndarray, zs: np.ndarray, cuts: list[dict]) -> np.ndarray:
    """The ground under the masonry that is set into the bank or bed: each flight of steps cuts
    the bank below its treads; a cascade's sill raises the bed to just under its crest upstream
    and drops it downstream."""
    out = out.copy()
    for cut in cuts:
        if cut["kind"] == "steps":
            fx, fz = cut["face"]
            nx, nz = cut["normal"]
            tx, tz = cut["tangent"]
            back = (xs - fx) * nx + (zs - fz) * nz  # cm into the bank
            across = (xs - fx) * tx + (zs - fz) * tz
            beside = np.abs(across) <= cut["half"]
            inside = (back >= -10) & (back <= cut["back"]) & beside
            # From the bed at the face up to the flight's top at its back, below the treads.
            share = np.clip(back / max(cut["back"], 1), 0, 1)
            below = cut["top"] - cut["height"] + share * cut["height"] - 20
            out = np.where(inside, np.minimum(out, below), out)
            # Behind the threshold the path meets the top step flush.
            behind = (back > cut["back"]) & (back <= cut["back"] + 100) & beside
            out = np.where(behind, cut["top"] - 2, out)
        elif cut["kind"] == "cascade":
            ax, az = cut["at"]
            tx, tz = cut["tangent"]
            down = (xs - ax) * tx + (zs - az) * tz
            across = np.abs((xs - ax) * -tz + (zs - az) * tx)
            band = across <= cut["half"]
            up = band & (down >= -120) & (down < 0)
            foot = band & (down >= 0) & (down <= 120)
            out = np.where(up, np.minimum(np.maximum(out, cut["crest"] - 12), cut["crest"] - 12), out)
            out = np.where(foot, np.minimum(out, cut["crest"] - 35), out)
    return out


def fine_height(w: dict, subdivision: int, blocks, x: float, z: float) -> float | None:
    """The shaped fine ground (cm) at `(x, z)`, bilinear, if a block covers it."""
    step = w["step"] / subdivision
    for cell, _, shaped in blocks:
        fx = (x - w["origin"][0] - (cell[0] - w["zoneCell"][0]) * w["step"]) / step
        fz = (z - w["origin"][1] - (cell[1] - w["zoneCell"][1]) * w["step"]) / step
        if 0 <= fx < shaped.shape[1] - 1 and 0 <= fz < shaped.shape[0] - 1:
            c, r = int(fx), int(fz)
            u, v = fx - c, fz - r
            return float(shaped[r, c] * (1 - u) * (1 - v) + shaped[r, c + 1] * u * (1 - v)
                         + shaped[r + 1, c] * (1 - u) * v + shaped[r + 1, c + 1] * u * v)
    return None


def fine_patches(doc: dict, spec: dict, candidate: np.ndarray, masonry: dict | None):
    """The `fine` blocks shaped by the waterside: the patches, the candidate's coarse samples
    inside the blocks set to the shaped ground (so far tiles and coarse readers agree) and a
    report. `candidate` is the coarse ground (cm) after the channel stage; it is not changed."""
    fine = spec["fine"]
    subdivision, taper = fine["subdivision"], fine.get("taperSamples", 1)
    w = doc["window"]
    coarse = candidate.copy()
    shaped_blocks, reports = [], []
    for block in sorted(fine["blocks"], key=lambda b: (b["zoneCell"][1], b["zoneCell"][0])):
        cell, cells = tuple(block["zoneCell"]), tuple(block["cells"])
        surface = fine_ground.coarse_surface(candidate, w, cell, cells, subdivision)
        shaped, report = shape_block(doc, spec["waterside"], cell, cells, subdivision, surface, masonry)
        report["name"] = block.get("name", "")
        reports.append(report)
        shaped_blocks.append((cell, cells, shaped))
        # The block's inner lattice samples take the shaped ground.
        r0, c0 = cell[1] - w["zoneCell"][1], cell[0] - w["zoneCell"][0]
        inner = shaped[subdivision:-subdivision:subdivision, subdivision:-subdivision:subdivision]
        coarse[r0 + 1:r0 + cells[1], c0 + 1:c0 + cells[0]] = np.rint(inner)
    # A block's border keeps the coarse ground, so where a channel crosses it (blocks that meet
    # across a brook, candidate 4) the border samples take the shaped bed, or they dam it. Only
    # ever lowered, and the same for both blocks that share the border.
    for cell, cells, shaped in shaped_blocks:
        r0, c0 = cell[1] - w["zoneCell"][1], cell[0] - w["zoneCell"][0]
        lattice = np.rint(shaped[::subdivision, ::subdivision]).astype(np.int64)
        border = np.ones(lattice.shape, dtype=bool)
        border[1:-1, 1:-1] = False
        here = coarse[r0:r0 + cells[1] + 1, c0:c0 + cells[0] + 1]
        here[border] = np.minimum(here[border], lattice[border])
    patches = [fine_ground.patch_from_surface(coarse, w, cell, cells, subdivision, shaped, taper)
               for cell, cells, shaped in shaped_blocks]
    if masonry:
        # Boulders and riffles rest on the shaped bed where they lie.
        for placed in masonry["placements"]:
            piece = placed["asset"].removeprefix(KIT)
            if placed["id"].startswith("brook-bed-") and not piece.startswith("cascade"):
                x, _, z = placed["position"]
                height = fine_height(w, subdivision, shaped_blocks, x, z)
                if height is not None:
                    placed["position"][1] = int(round(height))
    return patches, coarse.astype(np.int64), reports
