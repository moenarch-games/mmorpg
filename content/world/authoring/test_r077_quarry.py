"""Fit two levels into an analytical uphill quarry without moving the route."""

import unittest

import numpy as np
import shapely

from r077_landscape import ROCK
from r077_quarry import carve_quarries
from r077_surface import Surface


class QuarryCutTests(unittest.TestCase):
    def setUp(self):
        xz = np.arange(-72.5, 75, 5)
        edge = np.arange(-75, 76, 5)
        y = 100 - 0.17 * xz[:, None] + np.zeros(len(xz))
        corners = 100 - 0.17 * edge[:, None] + np.zeros(len(edge))
        self.grid = {"x": xz, "z": xz, "height": y, "height_corners": corners, "cell": 5,
                     "mask": np.ones_like(y, dtype=bool), "water": np.zeros_like(y, dtype=bool),
                     "road": np.zeros_like(y, dtype=bool)}
        self.cover = np.full(y.shape, ROCK)
        self.site = {"id": "test", "kind": "quarry", "x": 0, "z": 0, "grade": 100, "radius": 30, "yaw": 0}
        self.region = shapely.box(-75, -75, 75, 75)
        self.water = shapely.box(14, -43, 26, -19)
        self.route = shapely.LineString([(0, 0), (0, 60)]).buffer(2.5)

    def cut(self, depth):
        return carve_quarries(self.grid, self.cover, [self.site], self.region, self.water, self.route, depth)

    def test_domain_and_zero_cut(self):
        self.assertEqual(self.cut(0), (self.grid, []))
        for depth in (-1, 7, float("nan")):
            with self.subTest(depth=depth), self.assertRaisesRegex(ValueError, "Quarry cut depth"):
                self.cut(depth)

    def test_excavation_has_two_levels_and_preserves_protected_ground(self):
        original = Surface(self.grid, self.cover)
        cut_grid, report = self.cut(6)
        carved = Surface(cut_grid, self.cover)
        self.assertEqual([entry["id"] for entry in report], ["test"])
        self.assertGreater(report[0]["excavationM3"], 0)
        self.assertGreater(report[0]["maximumCutMetres"], 3)
        for field in ("height", "height_corners"):
            difference = self.grid[field] - cut_grid[field]
            self.assertGreaterEqual(difference.min(), 0)
            self.assertLessEqual(difference.max(), 6)
        self.assertGreater(carved.height_at(0, -34) - carved.height_at(0, -20), 2)
        self.assertGreater(carved.height_at(0, -49) - carved.height_at(0, -34), 2)
        x = np.array([0, 1, 15, 23, 50])
        z = np.array([0, -3, -27, -39, -22])
        np.testing.assert_array_equal(carved.height_at(x, z), original.height_at(x, z))
        np.testing.assert_array_equal(self.cut(6)[0]["height_corners"], cut_grid["height_corners"])
