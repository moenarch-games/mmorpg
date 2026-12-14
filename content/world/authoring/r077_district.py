"""Compose the inhabited district over the verified haul network and its sampled relief."""

import math

from shapely import LineString, Point, Polygon

from r077_town import place_town
from r077_cave import cave_kit, place_cave
from r077_residents import place_residents, street_route


def _station(point):
    # Match shared graph vertices after independent floating-point height interpolation.
    return tuple(round(float(v), 6) for v in point)


def build_district(grid, land, surface, tracks, public):
    town = place_town(grid, land, surface)
    cave = place_cave(grid, land, surface, town, cave_kit(public))
    people = place_residents(grid, land, surface, town, cave)
    haul = [[_station(v) for v in line] for line in tracks]
    local_paths = [*town["streets"], cave["path"]]
    network = haul + [list(map(_station, line)) for line in local_paths]
    # The visible track lies just above the sampled terrain. Join at that horizontal
    # station only, so a tunnel and its overlying summit cannot become adjacent.
    stations = {(x, z): (x, y, z) for line in haul for x, y, z in line}
    for portal in (town["connection"], cave["roadAnchor"]):
        entrance = _station(portal)
        track = stations.get((entrance[0], entrance[2]))
        if track is None or abs(track[1] - entrance[1]) > 0.25:
            raise ValueError(f"Access path misses its haul track at {entrance}")
        if track != entrance:
            network.append([track, entrance])
    square = [town["x"], town["height"], town["z"]]
    to_cave = [list(v) for v in street_route(network, _station(square), _station(cave["chamber"]))]
    if len(people) != len(town["buildings"]) or len(set(p["id"] for p in people)) != len(people):
        raise ValueError("Each building must have a distinct resident and an accessible routine")
    polygon = Polygon(grid["rings"][0], grid["rings"][1:])
    for resident in people:
        if not polygon.covers(LineString([(p[0], p[2]) for p in resident["route"]])):
            raise ValueError(f"{resident['id']} leaves the region")
    for position in (cave["mouth"], cave["chamber"], cave["summit"]):
        if not polygon.covers(Point(position[0], position[2])):
            raise ValueError("The hill or cave extends beyond the atlas")
    return {"town": town, "cave": cave, "residents": people, "townToChamber": to_cave,
            "townToChamberMetres": round(sum(math.dist(a, b) for a, b in zip(to_cave, to_cave[1:])), 1)}
