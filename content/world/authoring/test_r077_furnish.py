# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2", "shapely>=2.1,<3"]
# ///
"""Exercise fitted furniture with analytic footprints and room openings."""

from concurrent.futures import ThreadPoolExecutor
from itertools import combinations
from math import cos, degrees, sin
import unittest

from shapely import affinity
from shapely.geometry import LineString, Point, box
from shapely.ops import unary_union

from check_r077_furnish import check_room_access
from r077_furnish import fit_cottage_furniture

FOOTPRINTS = {
    "bed": box(-0.5, -1.0, 0.5, 1.0),
    "table": box(-0.7, -0.4, 0.7, 0.4),
    "chair": box(-0.225, -0.225, 0.225, 0.225),
    "chest": box(-0.46, -0.262, 0.46, 0.27),
}


class FurnishTest(unittest.TestCase):
    def test_longhouse_offset_entry_can_turn_past_the_open_door(self):
        floor = box(-5.68, -3.18, 5.68, 3.18)
        open_leaf = box(2.355, 2.224, 2.5, 3.39)
        threshold = (3, 3.5)
        sweep = Point(2.42, 3.38).buffer(1.18)
        parts = fit_cottage_furniture(floor, threshold, sweep, [(5.68, 0)], FOOTPRINTS, 38, open_leaf=open_leaf)
        hulls = [affinity.translate(affinity.rotate(FOOTPRINTS[part["asset"]], -degrees(part["yaw"]), origin=(0, 0)),
                                    *part["position"]) for part in parts]
        check_room_access(floor, threshold, (0, -1), [open_leaf, *hulls], [Point(part["access"]) for part in parts])

    def test_independent_route_check_rejects_a_blocked_aid_and_closed_entry(self):
        floor = box(0, 0, 6, 6)
        target = [Point(5, 1)]
        check_room_access(floor, (3, 6), (0, -1), [], target)
        with self.assertRaisesRegex(ValueError, "furniture use point"):
            check_room_access(floor, (3, 6), (0, -1), [box(4, 0, 4.1, 6)], target)
        with self.assertRaisesRegex(ValueError, "entrance"):
            check_room_access(floor, (3, 6), (0, -1), [box(0, 4.5, 6, 5)], target)

    def test_refined_lattice_proves_a_narrow_body_width_passage(self):
        floor = box(0, 0, 6, 6)
        check_room_access(floor, (3, 6), (0, -1), [box(0, 2.4, 2.63, 2.5), box(3.37, 2.4, 6, 2.5)], [Point(3, 1)])
        with self.assertRaisesRegex(ValueError, "furniture use point"):
            check_room_access(floor, (3, 6), (0, -1), [box(0, 2.4, 2.66, 2.5), box(3.34, 2.4, 6, 2.5)], [Point(3, 1)])

    def assert_reachable_furniture(self, room, threshold, sweep, placements):
        self.assertEqual({placement["asset"] for placement in placements}, FOOTPRINTS.keys())
        hulls = {}
        for placement in placements:
            asset = placement["asset"]
            hull = affinity.rotate(FOOTPRINTS[asset], -degrees(placement["yaw"]), origin=(0, 0))
            hulls[asset] = affinity.translate(hull, *placement["position"])
            self.assertTrue(room.covers(hulls[asset]))
            self.assertFalse(sweep.intersects(hulls[asset]))
        for first, second in combinations(hulls.values(), 2):
            self.assertGreaterEqual(first.distance(second), 0.12 - 1e-8)

        obstacles = unary_union([hull.buffer(0.35) for hull in hulls.values()])
        walkable = room.buffer(-0.35).difference(obstacles)
        x, z = threshold
        near_threshold = Point(x, z - 0.5)
        components = [walkable] if walkable.geom_type == "Polygon" else walkable.geoms
        component, = [part for part in components if part.covers(near_threshold)]
        self.assertTrue(component.covers(LineString([near_threshold, Point(0, 0)])))
        for placement in placements:
            self.assertTrue(component.covers(Point(placement["access"])))

        by_asset = {placement["asset"]: placement for placement in placements}
        chair = by_asset["chair"]
        cx, cz = chair["position"]
        tx, tz = by_asset["table"]["position"]
        self.assertAlmostEqual((tx - cx) * cos(chair["yaw"]) - (tz - cz) * sin(chair["yaw"]), 0)
        self.assertGreater((tx - cx) * sin(chair["yaw"]) + (tz - cz) * cos(chair["yaw"]), 0)
        self.assertAlmostEqual(hulls["table"].distance(hulls["chair"]), 0.22)

        bed = by_asset["bed"]
        bx, bz = bed["position"]
        head = Point(bx - sin(bed["yaw"]), bz - cos(bed["yaw"]))
        self.assertLess(room.boundary.distance(head), 0.08)
        chest = by_asset["chest"]
        x, z = chest["position"]
        inward = (Point(chest["access"]).x - x) * sin(chest["yaw"]) + (Point(chest["access"]).y - z) * cos(chest["yaw"])
        self.assertGreater(inward, 0)

    def test_planked_rectangular_room_and_window(self):
        room = box(-2.85, -2.85, 2.85, 2.85)
        threshold, sweep = (0, 2.85), box(-0.6, 2.0, 0.6, 2.85)
        window = (2.85, 0.5)
        placements = fit_cottage_furniture(room, threshold, sweep, [window], FOOTPRINTS, 15)
        self.assert_reachable_furniture(room, threshold, sweep, placements)
        table, = [placement for placement in placements if placement["asset"] == "table"]
        self.assertGreater(table["position"][0], 1.0)

    def test_recess_keeps_entry_clear_and_parallel_results_stable(self):
        room = box(-3.85, -2.85, 3.85, 2.85).difference(box(-0.6, 1.85, 0.6, 3.0))
        threshold, sweep = (0, 1.85), box(-0.6, 1.05, 0.6, 1.85)
        args = (room, threshold, sweep, [(-3.85, 0.5)], FOOTPRINTS, 1402)
        with ThreadPoolExecutor(max_workers=2) as pool:
            first, second = pool.map(lambda _: fit_cottage_furniture(*args), (0, 1))
        self.assertEqual(first, second)
        self.assert_reachable_furniture(room, threshold, sweep, first)

    def test_refuses_a_room_without_space_for_the_layout(self):
        room = box(-0.6, -0.8, 0.6, 0.8)
        with self.assertRaisesRegex(ValueError, "No cottage furniture layout"):
            fit_cottage_furniture(room, (0, 0.8), box(-0.4, 0.4, 0.4, 0.8), [], FOOTPRINTS, 1)


if __name__ == "__main__":
    unittest.main()
