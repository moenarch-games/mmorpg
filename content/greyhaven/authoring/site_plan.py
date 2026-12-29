"""Bounded Delving Track site and layout proposals over the accepted 4 m fixture (#1398)."""
from __future__ import annotations

from collections import Counter
import hashlib
import json

from PIL import Image, ImageDraw

import collision
from geography_fixture import REPO, Refused, sha256

ROAD = "Delving Track"
KIT = REPO / "crates/mmorpg-greyhaven/content/collision/settlement-props.json"
# The pilot reserves a 16 m square on existing ground. The two props sit one grid
# step either side of the centre, leaving the full centre line open to pedestrians.
PAD_CELLS = 2


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def integer(options, name, default, low, high):
    value = options.get(name, default)
    if type(value) is not int or not low <= value <= high:
        raise Refused(f"{name} must be a whole number between {low} and {high}")
    return value


class Ground:
    def __init__(self, fixture):
        self.fixture = fixture
        window = fixture["window"]
        self.ox, self.oz = window["origin"]
        self.cols, self.rows = window["columns"], window["rows"]
        self.step = window["step"]
        self.heights = fixture["layers"]["height"]
        self.bits = fixture["layers"]["rules"]
        self.area = fixture["layers"]["area"]
        self.subject = fixture["subject"]["area"]
        self.names = {rule["bit"]: rule["name"] for rule in fixture["rules"]}
        # An existing road/bank may be walked from. Everything else claimed by
        # gameplay, hydrology, authored work, or a biome stays clear even on the path.
        self.road = sum(1 << bit for bit, name in self.names.items() if name in {"road", "road-bank"})
        self.pavement = next(1 << bit for bit, name in self.names.items() if name == "road")

    def index(self, x, z):
        return z * self.cols + x

    def position(self, x, z):
        return [self.ox + x * self.step, self.oz + z * self.step]

    def cell(self, x, z):
        return ((x - self.ox + self.step // 2) // self.step, (z - self.oz + self.step // 2) // self.step)

    def refusal(self, x, z, allow_road):
        if not (0 <= x < self.cols and 0 <= z < self.rows):
            return "outside the exported window"
        i = self.index(x, z)
        if self.area[i] != self.subject:
            return "outside Delving Heights"
        bits = self.bits[i] & (~self.road if allow_road else -1)
        if bits:
            return self.names[(bits & -bits).bit_length() - 1]
        return None

    def height(self, cell):
        return self.heights[self.index(*cell)]


def assess(ground, start, direction, steps, grade, pad_relief):
    dx, dz = direction
    route = [(start[0] + n * dx, start[1] + n * dz) for n in range(steps + 1)]
    x, z = route[-1]
    # Check the whole 8 m route corridor, including the attachment to the existing road.
    for cx, cz in route:
        for side in (-1, 0, 1):
            reason = ground.refusal(cx + dz * side, cz - dx * side, True)
            if reason:
                return reason
    heights = []
    for px in range(x - PAD_CELLS, x + PAD_CELLS + 1):
        for pz in range(z - PAD_CELLS, z + PAD_CELLS + 1):
            reason = ground.refusal(px, pz, False)
            if reason:
                return reason
            heights.append(ground.height((px, pz)))
    relief = max(heights) - min(heights)
    if relief > pad_relief:
        return "pad needs grading"
    elevations = [ground.height(c) for c in route]
    rises = [abs(b - a) for a, b in zip(elevations, elevations[1:])]
    if 100 * max(rises) > grade * ground.step:
        return "approach exceeds grade"
    return {"site": ground.position(x, z), "route": [ground.position(*c) for c in route],
            "road": ROAD, "padHalfWidthCm": PAD_CELLS * ground.step, "padReliefCm": relief,
            "distanceCm": steps * ground.step, "totalRiseAndFallCm": sum(rises),
            "steepestRiseCmPerStep": max(rises), "stepCm": ground.step}


def plan(ground, options, inherited_seed):
    purpose = options.get("purpose", "trail rest")
    if purpose not in ("trail rest", "trail lookout"):
        raise Refused("Choose a trail rest or trail lookout")
    max_grade = integer(options, "maxGradePercent", 25, 1, 50)
    travel = integer(options, "targetMetres", 32, 16, 64)
    pad_relief = integer(options, "padReliefCm", 180, 1, 300)
    seed = integer(options, "seed", inherited_seed, 0, 2**32 - 1)
    pin = options.get("pin")
    if pin is not None and (not isinstance(pin, list) or len(pin) != 2 or any(type(n) is not int for n in pin)):
        raise Refused("A site pin is [x,z] in centimetres")
    profile = {"purpose": purpose, "maxGradePercent": max_grade, "targetMetres": travel,
               "padReliefCm": pad_relief, "seed": seed, "pin": pin}
    road = next(road for road in ground.fixture["roads"] if road["name"] == ROAD)
    # Profile points are sampled along the real road every 4 m.
    starts = sorted({ground.cell(x, z) for _, x, z, _ in road["profile"]})
    rejected, examples, eligible = Counter(), {}, []
    for start in starts:
        if ground.refusal(*start, True) or not ground.bits[ground.index(*start)] & ground.pavement:
            continue
        for direction in ((1, 0), (0, 1), (-1, 0), (0, -1)):
            for steps in range(4, 17):
                at = ground.position(start[0] + direction[0] * steps, start[1] + direction[1] * steps)
                if pin is not None and pin != at:
                    continue
                candidate = assess(ground, start, direction, steps, max_grade, pad_relief)
                if isinstance(candidate, str):
                    rejected[candidate] += 1
                    examples.setdefault(candidate, at)
                    continue
                # Shorter climbs and the designer's travel target guide both purposes.
                # A lookout values elevation, a rest values a level stopping place.
                cost = (abs(candidate["distanceCm"] - travel * 100) + candidate["totalRiseAndFallCm"]
                        + candidate["padReliefCm"])
                if purpose == "trail lookout":
                    cost -= ground.height(ground.cell(*at))
                eligible.append((cost, digest([seed, at, start]), candidate))
    if not eligible:
        raise Refused(f"No suitable site for {profile}. Conflicts: {dict(rejected.most_common())}. "
                      "Review the pin, approach or pad requirements, or request a reviewed upstream terrain revision.")
    eligible.sort(key=lambda result: result[:2])
    # Seed chooses among the five best approaches; all have passed the hard constraints.
    shortlist = eligible[:5]
    chosen = shortlist[seed % len(shortlist)]
    return profile, {"add": chosen[2], "remove": [], "alternatives": {
        "suitable": len(eligible), "selectedCostCm": chosen[0],
        "otherSuitable": [{"site": result[2]["site"], "costCm": result[0]} for result in shortlist if result != chosen],
        "rejected": [{"reason": why, "count": n, "exampleCm": examples[why]} for why, n in rejected.most_common()]}}


def layout(ground, site, options):
    plan = site["diff"]["add"]
    x, z = plan["site"]
    cx, cz = ground.cell(x, z)
    rx, rz = plan["route"][-2]
    dx, dz = (x - rx) // ground.step, (z - rz) // ground.step
    seed = integer(options, "seed", site["profile"]["seed"], 0, 2**32 - 1)
    side = options.get("benchSide", "seeded")
    if side not in ("seeded", "left", "right"):
        raise Refused("Choose a seeded, left or right bench")
    left = (seed % 2 == 0) if side == "seeded" else side == "left"
    direction = 1 if left else -1
    kit = json.loads(KIT.read_bytes())
    # Both geometry and collision use exactly the committed kit's key, frame and
    # scale. Reject stale locally fetched art using the collision generator's identity.
    bundle, name = collision.KITS["settlement.props."]
    _, descriptor_hash = collision.descriptor(bundle, name)
    if descriptor_hash != kit["sources"][name]["descriptor"]:
        raise Refused("Fetched settlement.props differs from the committed collision source; review the kit")
    art = {entry["key"]: entry for entry in json.loads((bundle / "manifest.json").read_bytes())["assets"]}
    assets = ("bench", "fingerpost" if site["profile"]["purpose"] == "trail rest" else "lantern-post")
    additions = []
    for index, short in enumerate(assets):
        asset = "settlement.props." + short
        if asset not in art or not kit["assets"].get(asset):
            raise Refused(f"Missing art or solid parts for {asset}")
        scene = art[asset]
        if sha256(bundle / scene["path"]) != scene["sha256"]:
            raise Refused(f"Scene differs from the fetched bundle manifest for {asset}")
        sign = direction if index == 0 else -direction
        px, pz = cx + dz * sign, cz - dx * sign
        wx, wz = ground.position(px, pz)
        y = ground.height((px, pz))
        quarter = [(0, 1), (1, 0), (0, -1), (-1, 0)].index((-dz * sign, dx * sign))
        meshes = []
        for part in kit["assets"][asset]:
            vertices = []
            for vx, vy, vz in part["vertices"]:
                tx, tz = collision.turn(vx, vz, quarter)
                if max(abs(wx + tx - x), abs(wz + tz - z)) > plan["padHalfWidthCm"]:
                    raise Refused(f"{asset} extends beyond the accepted pad")
                vertices.append([wx + tx, y + vy, wz + tz])
            meshes.append({"name": part["name"], "vertices": vertices, "triangles": part["triangles"]})
        additions.append({"id": "delving-trail-" + short, "asset": asset, "position": [wx, y, wz],
                          "sceneSha256": scene["sha256"], "yaw": quarter * 16384, "scale": [1000, 1000, 1000], "collision": meshes})
    return {"seed": seed, "benchSide": side}, {"add": {"placements": additions, "path": plan["route"],
        "pad": {"centre": plan["site"], "halfWidthCm": plan["padHalfWidthCm"], "gradingCm": 0}},
        "remove": []}



def previews(folder, ground, site, construction=None):
    """Same crop and colour scale for the accepted parent and each proposed diff."""
    plan = site["diff"]["add"]
    x, z = plan["site"]
    route = plan["route"]
    margin = 4 * ground.step
    left = min(p[0] for p in route) - margin
    top = min(p[1] for p in route) - margin
    side = max(max(p[0] for p in route) - left, max(p[1] for p in route) - top) + margin
    pixels = 480
    def point(wx, wz):
        return (round((wx - left) * pixels / side), round((wz - top) * pixels / side))
    base = Image.new("RGB", (pixels, pixels))
    draw = ImageDraw.Draw(base)
    x0, z0 = ground.cell(left, top)
    x1, z1 = ground.cell(left + side, top + side)
    centre_y = ground.height(ground.cell(x, z))
    for cx in range(x0, x1 + 1):
        for cz in range(z0, z1 + 1):
            wx, wz = ground.position(cx, cz)
            if not (0 <= cx < ground.cols and 0 <= cz < ground.rows):
                continue
            bits = ground.bits[ground.index(cx, cz)]
            shade = max(-40, min(55, (ground.height((cx, cz)) - centre_y) // 10))
            rgb = (94, 120, 84)
            if bits & ground.road:
                rgb = (158, 133, 95)
            if bits & ~ground.road:
                rgb = (154, 91, 83)
            half = ground.step // 2
            draw.rectangle([point(wx-half, wz-half), point(wx+half, wz+half)],
                           fill=tuple(n + shade for n in rgb))
    def mark_plan(img):
        draw = ImageDraw.Draw(img)
        draw.line([point(*p) for p in route], fill="#bdeaff", width=4)
        half = plan["padHalfWidthCm"]
        draw.rectangle([point(x-half, z-half), point(x+half, z+half)], outline="#fff3ac", width=3)
    if construction:
        mark_plan(base)
    base.save(folder / "before.png")
    if construction:
        draw = ImageDraw.Draw(base)
        for obj in construction["diff"]["add"]["placements"]:
            for mesh in obj["collision"]:
                for triangle in mesh["triangles"]:
                    draw.polygon([point(mesh["vertices"][i][0], mesh["vertices"][i][2])
                                  for i in triangle], fill="#2b184d", outline="#eabfff")
    else:
        mark_plan(base)
    base.save(folder / "after.png")
