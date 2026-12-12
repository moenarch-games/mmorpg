"""Corrupt the reported gate, grade and traversable mesh independently of the fitter."""

from copy import deepcopy
import unittest

import shapely

from check_r077_hay_meadow import check_cart_route


class CartAccessTest(unittest.TestCase):
    def setUp(self):
        path = [[0, 0, 7], [0, .1, 5], [0, .2, 3]]
        self.meadow = {"walkFromRoad": path, "path": path, "connection": path[0], "approach": path[-1],
                       "gate": path[1], "gateWidth": 3.2, "maxGradePercent": 5}
        edge = shapely.LineString([(-5, 5), (-1.6, 5)])
        self.rails = [edge.buffer(.07, cap_style="flat"), shapely.box(1.6, 4.93, 5, 5.07)]
        self.field = shapely.box(-5, -5, 5, 5)
        self.tread = shapely.box(-1.2, 3, 1.2, 7)
        self.tracks = [[[-3, 0, 7], [0, 0, 7], [3, 0, 7]]]

    def check(self, meadow=None, tread=None, rails=None):
        return check_cart_route(meadow or self.meadow, self.tracks, self.field,
                                self.rails if rails is None else rails, [],
                                self.tread if tread is None else tread)

    def test_cart_fits_mesh_from_road_to_field(self):
        self.assertAlmostEqual(self.check(), 3.2)

    def test_detects_misreported_grade_missing_mesh_and_blocked_gate(self):
        meadow = deepcopy(self.meadow)
        meadow["maxGradePercent"] = 0
        with self.assertRaisesRegex(ValueError, "grade"):
            self.check(meadow)
        with self.assertRaisesRegex(ValueError, "tread"):
            self.check(tread=self.tread.difference(shapely.box(.3, 4, .6, 5)))
        with self.assertRaisesRegex(ValueError, "gate"):
            self.check(rails=[*self.rails, shapely.box(1.23, 4.9, 1.3, 5.1)])
