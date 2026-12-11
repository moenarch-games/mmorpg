"""Fit visual cottage furniture in the house's measured local floor frame."""

from dataclasses import dataclass
from math import pi
from random import Random

from shapely import affinity
from shapely.geometry import LineString, Point, Polygon
from shapely.ops import nearest_points, unary_union

BODY_RADIUS = 0.35
WALL_GAP = 0.07
FURNITURE_GAP = 0.12
TABLE_CHAIR_GAP = 0.22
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
    turn: int
    hull: Polygon
    access: tuple[Point, ...]

    def record(self, access):
        return {"asset": self.asset, "position": [self.x, self.z],
                "yaw": self.turn * pi / 2, "access": [access.x, access.y]}


def _sites(low, high):
    intervals = max(1, round((high - low) / GRID_SPACING))
    return [low + (high - low) * i / intervals for i in range(intervals + 1)]


def _polygons(geometry):
    if geometry.geom_type == "Polygon":
        return (geometry,)
    return tuple(part for part in geometry.geoms if part.geom_type == "Polygon")


def fit_cottage_furniture(room, threshold, door_sweep, windows, footprints, seed, *, open_leaf=None, keep_clear=None):
    """Return placements with an accessible target for each prop or raise ValueError."""
    if room.is_empty or not room.is_valid:
        raise ValueError("Expected a valid cottage floor polygon")
    low_x, low_z, high_x, high_z = room.bounds
    tx, tz = threshold
    room_centre = Point((low_x + high_x) / 2, (low_z + high_z) / 2)
    walking_room = room.buffer(-BODY_RADIUS)
    if open_leaf is not None:
        walking_room = walking_room.difference(open_leaf.buffer(BODY_RADIUS))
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
                or (keep_clear is not None and hull.distance(keep_clear) <= BODY_RADIUS)):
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
        for component in _polygons(walking_room.difference(obstacles)):
            if not component.covers(central_walk):
                continue
            targets = [
                max((target for target in prop.access if component.covers(target)),
                    key=component.boundary.distance, default=None)
                for prop in props
            ]
            if all(target is not None for target in targets):
                return [prop.record(target) for prop, target in zip(props, targets)]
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
