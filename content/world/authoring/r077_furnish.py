"""Fit visual cottage furniture in the house's measured local floor frame."""

from dataclasses import dataclass
from itertools import product
from math import atan2, cos, degrees, hypot, pi, sin
from random import Random

from shapely import affinity
from shapely.geometry import LineString, Point, Polygon
from shapely.geometry.polygon import orient
from shapely.ops import nearest_points, unary_union

BODY_RADIUS = 0.35
WALL_GAP = 0.07
FURNITURE_GAP = 0.12
HEARTH_WALL_GAP = 0.02
HEARTH_FURNITURE_GAP = 0.30
TABLE_CHAIR_GAP = 0.22
WORKROOM_WINDOW_CLEARANCE = 0.9
ACCESS_OFFSET = BODY_RADIUS + 0.06
GRID_SPACING = 0.35
SEARCH_LIMIT = 4000

# Local +Z is the front of the chair and chest; the bed head is along -Z.
FRONTS = ((0, 1), (1, 0), (0, -1), (-1, 0))
FRONT_BOUND = (3, 2, 1, 0)
ACCESS_SIDES = {"bed": (1, 3), "chest": (0,), "chair": (1, 3, 2), "table": (0, 1, 2, 3)}


@dataclass(frozen=True)
class Placement:
    asset: str
    x: float
    z: float
    turn: float
    hull: Polygon
    access: tuple[Point, ...]

    def record(self, access):
        return {"asset": self.asset, "position": [self.x, self.z],
                "yaw": self.turn * pi / 2, "access": [access.x, access.y]}


def gable_hearth(chimney, wall_inset, footprint):
    """Seat the measured hearth against the inside of its chimney gable."""
    yaw = chimney["yaw"] + pi
    dx, dz = sin(yaw), cos(yaw)
    inward = (round(dx), round(dz))
    if hypot(dx - inward[0], dz - inward[1]) > 1e-8:
        raise ValueError("The cooking hearth needs an orthogonal chimney gable")
    _, back, _, front = footprint.bounds
    setback = wall_inset + HEARTH_WALL_GAP - back
    x = chimney["position"][0] + setback * inward[0]
    z = chimney["position"][2] + setback * inward[1]
    hull = affinity.translate(affinity.rotate(footprint, -degrees(yaw), origin=(0, 0)), x, z)
    access = Point(x + (front + ACCESS_OFFSET) * inward[0], z + (front + ACCESS_OFFSET) * inward[1])
    return Placement("hearth", x, z, yaw / (pi / 2), hull, (access,))


def _sites(low, high):
    intervals = max(1, round((high - low) / GRID_SPACING))
    return [low + (high - low) * i / intervals for i in range(intervals + 1)]


def _polygons(geometry):
    if geometry.geom_type == "Polygon":
        return (geometry,)
    return tuple(part for part in geometry.geoms if part.geom_type == "Polygon")


def fit_cottage_furniture(room, threshold, door_sweep, windows, footprints, seed, *, open_leaf=None, keep_clear=None,
                          hearth=None):
    """Return placements with an accessible target for each prop or raise ValueError."""
    if room.is_empty or not room.is_valid:
        raise ValueError("Expected a valid cottage floor polygon")
    low_x, low_z, high_x, high_z = room.bounds
    tx, tz = threshold
    room_centre = Point((low_x + high_x) / 2, (low_z + high_z) / 2)
    walking_room = room.buffer(-BODY_RADIUS)
    if open_leaf is not None:
        walking_room = walking_room.difference(open_leaf.buffer(BODY_RADIUS))
    if hearth is not None:
        if (not room.covers(hearth.hull) or hearth.hull.intersects(door_sweep)
                or (keep_clear is not None and hearth.hull.distance(keep_clear) <= BODY_RADIUS)):
            raise ValueError("The chimney gable cannot seat the hearth clear of the doorway and workroom")
        walking_room = walking_room.difference(hearth.hull.buffer(BODY_RADIUS))
    entry_ray = LineString([(tx, tz), (tx, low_z)])
    entry_segment = walking_room.intersection(entry_ray)
    if entry_segment.is_empty or entry_segment.distance(Point(tx, tz)) > 2 * BODY_RADIUS:
        raise ValueError("No body-width passage from the cottage threshold")
    entry = nearest_points(Point(tx, tz), entry_segment)[1]
    central_walk = LineString([entry, room_centre])
    if open_leaf is not None and not walking_room.covers(central_walk):
        # With an offset door the direct line can cut across the open leaf.
        # Continue inward past the leaf before turning toward the centre.
        turn = Point(tx, open_leaf.bounds[1] - BODY_RADIUS - 0.02)
        central_walk = LineString([entry, turn, room_centre])
    if not walking_room.covers(central_walk):
        raise ValueError("No body-width passage to the middle of the cottage")
    prop_room = room.buffer(-WALL_GAP)
    window_points = [Point(window) for window in windows]
    random = Random(seed)
    rotated = {
        asset: [affinity.rotate(hull, -90 * turn, origin=(0, 0)) for turn in range(4)]
        for asset, hull in footprints.items()
    }

    def place(asset, x, z, turn):
        hull = affinity.translate(rotated[asset][turn], x, z)
        if (not prop_room.covers(hull) or hull.intersects(door_sweep)
                or hull.distance(central_walk) <= BODY_RADIUS
                or (keep_clear is not None and hull.distance(keep_clear) <= BODY_RADIUS)
                or (hearth is not None and hull.distance(hearth.hull) < HEARTH_FURNITURE_GAP)):
            return None
        left, back, right, front = hull.bounds
        access = (Point(x, front + ACCESS_OFFSET), Point(right + ACCESS_OFFSET, z),
                  Point(x, back - ACCESS_OFFSET), Point(left - ACCESS_OFFSET, z))
        targets = tuple(access[(turn + offset) % 4] for offset in ACCESS_SIDES[asset]
                        if walking_room.covers(access[(turn + offset) % 4]))
        if targets:
            return Placement(asset, x, z, turn, hull, targets)
        return None

    def along_wall(asset, turn):
        left, back, right, front = rotated[asset][turn].bounds
        xs = _sites(low_x + WALL_GAP - left, high_x - WALL_GAP - right)
        zs = _sites(low_z + WALL_GAP - back, high_z - WALL_GAP - front)
        if turn % 2:
            x = xs[0 if turn == 1 else -1]
            return ((x, z) for z in zs)
        z = zs[0 if turn == 0 else -1]
        return ((x, z) for x in xs)

    def wall_placements(asset):
        placements = []
        for turn in (0, 1, 3, 2):
            for x, z in along_wall(asset, turn):
                prop = place(asset, x, z, turn)
                if prop:
                    front_wall_penalty = 4 if turn == 2 else 0
                    score = front_wall_penalty + (z - low_z) / 2 + random.random() / 4
                    placements.append((score, prop))
        return [prop for _, prop in sorted(placements, key=lambda item: item[0])]

    def dining_placements():
        placements = []
        for turn, (dx, dz) in enumerate(FRONTS):
            chair_turn = (turn + 2) % 4
            table_edge = rotated["table"][turn].bounds[FRONT_BOUND[turn]]
            chair_edge = rotated["chair"][chair_turn].bounds[FRONT_BOUND[chair_turn]]
            gap = TABLE_CHAIR_GAP + (dx + dz) * (table_edge - chair_edge)
            for x in _sites(low_x, high_x):
                for z in _sites(low_z, high_z):
                    table = place("table", x, z, turn)
                    if table is None:
                        continue
                    chair = place("chair", x + dx * gap, z + dz * gap, chair_turn)
                    if chair is None or table.hull.distance(chair.hull) < FURNITURE_GAP:
                        continue
                    score = min((table.hull.distance(window) for window in window_points), default=0.0)
                    placements.append((score + random.random() / 3, table, chair))
        return [(table, chair) for _, table, chair in sorted(placements, key=lambda item: item[0])]

    def clears(prop, others):
        return all(prop.hull.distance(other.hull) >= FURNITURE_GAP for other in others)

    def connected_layout(props):
        obstacles = unary_union([prop.hull.buffer(BODY_RADIUS) for prop in props])
        fittings = props if hearth is None else (*props, hearth)
        for component in _polygons(walking_room.difference(obstacles)):
            if not component.covers(central_walk):
                continue
            targets = [
                max((target for target in prop.access if component.covers(target)),
                    key=component.boundary.distance, default=None)
                for prop in fittings
            ]
            if all(target is not None for target in targets):
                return [prop.record(target) for prop, target in zip(fittings, targets)]
        return None

    beds = wall_placements("bed")
    chests = wall_placements("chest")
    checked = 0
    for table, chair in dining_placements():
        for bed in beds:
            if not clears(bed, (table, chair)):
                continue
            for chest in chests:
                if not clears(chest, (table, chair, bed)):
                    continue
                layout = connected_layout((bed, table, chair, chest))
                if layout is not None:
                    return layout
                checked += 1
                if checked >= SEARCH_LIMIT:
                    raise ValueError("No reachable cottage furniture layout within the placement search")
    raise ValueError("No cottage furniture layout fits the room")


def fit_workroom_furniture(room, portal, windows, footprints, seed):
    """Fit the loom and spinning wheel on measured boards, including the portal notch.

    Coordinates and returned yaw use the house frame. The portal is the centre
    of the shared opening on the seam, and window points are the module centres.
    """
    if not isinstance(room, Polygon) or room.is_empty or not room.is_valid:
        raise ValueError("Expected a valid workroom floor polygon")

    # The inward normal of each floor edge is its left normal on a CCW ring.
    ring = orient(room).exterior.coords
    edges = []
    for (x, z), (end_x, end_z) in zip(ring, ring[1:]):
        length = hypot(end_x - x, end_z - z)
        if length > 0:
            edges.append(((x, z), length, (-(end_z - z) / length, (end_x - x) / length)))

    tolerance = 1e-8
    floor = room.buffer(tolerance)
    walking_room = room.buffer(-BODY_RADIUS)
    doorway = Point(portal)
    centre = room.centroid
    entries = []
    for _, _, (dx, dz) in edges:
        ray = LineString([portal, (doorway.x + dx * 2 * BODY_RADIUS, doorway.y + dz * 2 * BODY_RADIUS)])
        inset = walking_room.intersection(ray)
        if inset.is_empty:
            continue
        entry = nearest_points(doorway, inset)[1]
        approach = doorway if entry.equals(doorway) else LineString([doorway, entry])
        corridor = approach.buffer(BODY_RADIUS, cap_style="flat") if approach.length else doorway.buffer(BODY_RADIUS)
        if floor.covers(corridor):
            # Leave room to come through the opening before turning toward a station.
            clear_ray = ray if floor.covers(ray.buffer(BODY_RADIUS, cap_style="flat")) else approach
            entries.append((entry.distance(doorway), entry, clear_ray))
    if not entries:
        raise ValueError("No body-width passage from the workroom portal")
    _, entry, approach = min(entries, key=lambda candidate: candidate[0])

    assets = ("loom", "spinning-wheel")
    window_points = [Point(window) for window in windows]
    random = Random(seed)

    def wall_placements(asset, gap):
        candidates = []
        prop_room = room.buffer(-gap + tolerance)
        hull = footprints[asset]
        left, back, right, front = hull.bounds
        for anchor, edge_length, (dx, dz) in edges:
            low = gap - left
            high = edge_length - gap - right
            if low > high:
                continue
            yaw = atan2(dx, dz)
            wall_hull = affinity.rotate(hull, -degrees(yaw), origin=(0, 0))
            wall_access = affinity.rotate(Point((left + right) / 2, front + ACCESS_OFFSET),
                                          -degrees(yaw), origin=(0, 0))
            setback = gap - back
            for offset in _sites(low, high):
                x = anchor[0] + offset * dz + setback * dx
                z = anchor[1] - offset * dx + setback * dz
                translated = affinity.translate(wall_hull, x, z)
                access = affinity.translate(wall_access, x, z)
                if (not prop_room.covers(translated) or not walking_room.covers(access)
                        or translated.distance(approach) <= BODY_RADIUS
                        or translated.distance(centre) <= BODY_RADIUS):
                    continue
                window_distance = min((translated.distance(window) for window in window_points), default=float("inf"))
                if asset == "loom" and window_distance < WORKROOM_WINDOW_CLEARANCE:
                    continue
                # Put the wheel near the light. On unlit walls the seed breaks ties.
                score = (window_distance if asset == "spinning-wheel" and window_points else 0) + random.random() / 4
                candidates.append((score, Placement(asset, x, z, yaw / (pi / 2), translated, (access,))))
        return [placement for _, placement in sorted(candidates, key=lambda candidate: candidate[0])]

    preferred_looms, preferred_wheels = [wall_placements(asset, WALL_GAP) for asset in assets]
    checked = 0

    def reachable(pairs):
        nonlocal checked
        for loom, wheel in pairs:
            checked += 1
            if checked > SEARCH_LIMIT:
                raise ValueError("No reachable workroom furniture layout within the placement search")
            if loom.hull.distance(wheel.hull) < FURNITURE_GAP:
                continue
            obstacles = loom.hull.buffer(BODY_RADIUS).union(wheel.hull.buffer(BODY_RADIUS))
            for component in _polygons(walking_room.difference(obstacles)):
                if (component.distance(entry) <= tolerance
                        and all(component.covers(point) for point in (centre, *loom.access, *wheel.access))):
                    return [prop.record(prop.access[0]) for prop in (loom, wheel)]
        return None

    layout = reachable(product(preferred_looms, preferred_wheels))
    if layout is not None:
        return layout
    tight_looms, tight_wheels = [wall_placements(asset, 0) for asset in assets]
    for looms, wheels in ((preferred_looms, tight_wheels), (tight_looms, preferred_wheels), (tight_looms, tight_wheels)):
        layout = reachable(product(looms, wheels))
        if layout is not None:
            return layout
    raise ValueError("No reachable workroom furniture layout fits the room")
