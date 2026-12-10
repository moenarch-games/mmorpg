"""Check the actual placed meadow instances against an analytical inclined site."""

from collections import defaultdict
import unittest

import numpy as np
from shapely import LineString, Point, Polygon

from r077_surface import Surface
from r077_verges import add_verges


class VergeTests(unittest.TestCase):
    def test_patch_roots_follow_ground_and_leave_water_and_access_clear(self):
        axis = np.arange(2.5, 120, 5)
        x, z = np.meshgrid(axis, axis)
        grid = {"x": axis, "z": axis, "cell": 5, "height": 20 + x * 0.06 - z * 0.04,
                "water": x > 95, "rings": [[[0, 0], [120, 0], [120, 120], [0, 120]]]}
        paths = [[10, 0, 50], [83, 0, 50]]
        lot = {"x": 45, "z": 59, "yaw": 0, "width": 10, "depth": 7}
        land = {"sites": [{"x": 103, "z": 85, "radius": 4}], "lanes": [[[10, 50], [115, 50]]],
                "district": {"town": {"x": 30, "z": 50, "square": {"radius": 5},
                                      "buildings": [lot], "streets": [paths]},
                             "cave": {"path": paths, "summitPath": paths, "clearings": [[14, 53, 5]]}}}
        surface = Surface(grid, None)

        class Scene:
            def __init__(self):
                self.rows = defaultdict(list)

            def model_instances(self, path, name, placements):
                self.rows[path].extend(placements.tolist())

        first, replay = Scene(), Scene()
        counts = add_verges(first, surface, grid, land, 73)
        self.assertEqual(counts, add_verges(replay, surface, grid, land, 73))
        self.assertEqual(first.rows, replay.rows)
        self.assertGreater(sum(counts.values()), 40)
        thin, absent = Scene(), Scene()
        reduced = add_verges(thin, surface, grid, land, 73, budget=18)
        self.assertEqual(sum(reduced.values()), 18)
        for path, rows in thin.rows.items():
            self.assertTrue(all(row in first.rows[path] for row in rows))
        self.assertEqual(add_verges(absent, surface, grid, land, 73, budget=0), {})
        self.assertFalse(absent.rows)
        reserved = Scene()
        original_rows = [(path, tuple(row)) for path, rows in first.rows.items() for row in rows]
        _, (reserve_x, _, reserve_z, *_rest) = original_rows[0]
        add_verges(reserved, surface, grid, land, 73, extra_clearings=[[reserve_x, reserve_z, 2]])
        survivors = {(path, tuple(row)) for path, rows in reserved.rows.items() for row in rows}
        expect = {(path, row) for path, row in original_rows if np.hypot(row[0] - reserve_x, row[2] - reserve_z) > 3.6}
        self.assertEqual(survivors, expect)
        yard = Polygon([(40, 55.5), (50, 55.5), (50, 62.5), (40, 62.5)])
        road = LineString([(10, 50), (115, 50)])
        for rows in first.rows.values():
            for px, y, pz, yaw, sx, sy, sz in rows:
                point = Point(px, pz)
                self.assertLess(px, 95 - 1.59)
                self.assertGreater(yard.distance(point), 1.59)
                self.assertGreater(road.distance(point), 2.6 + 1.59)
                self.assertGreater(point.distance(Point(30, 50)), 5 + 1.59)
                self.assertAlmostEqual(y, 20 + px * 0.06 - pz * 0.04)
