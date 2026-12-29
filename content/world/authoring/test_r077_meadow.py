"""Fit a dry fenced hay meadow and keep its cart approach clear."""

from copy import deepcopy
import unittest

import numpy as np
import shapely

from r077_glb import Scene
from r077_meadow import FENCE, HAYSTACK, PATH_HALF_WIDTH, add_meadow, place_meadow
from r077_surface import Surface


class HayMeadowTest(unittest.TestCase):
    def setUp(self):
        axis = np.arange(-53.75, 53.76, 2.5)
        x, z = np.meshgrid(axis, axis)
        self.grid = {"x": axis, "z": axis, "cell": 2.5, "height": 250 + .015 * x + .012 * z,
                     "water": x > 32, "mask": np.ones_like(x, dtype=bool),
                     "rings": [[[-55, -55], [55, -55], [55, 55], [-55, 55]]]}
        self.road = [[i, 0] for i in range(-48, 49)]
        self.land = {
            "lanes": [self.road], "sites": [{"x": -30, "z": -18, "radius": 4}],
            "district": {"town": {"x": 0, "z": 0, "clearings": []}, "cave": {"clearings": []}},
        }
        self.surface = Surface(self.grid, None)

        def xyz(x, z):
            return [x, float(self.surface.height_at(x, z)), z]

        root, middle = xyz(-10, 0), xyz(-10, 7)
        self.house = {"position": xyz(0, 7), "footprint": [[-5, 6], [5, 6], [5, 11], [-5, 11]]}
        self.hamlet = {"connection": root, "paths": [[root, middle, xyz(0, 7)]],
                       "structures": [self.house], "fences": []}
        self.garden = {"path": [middle, xyz(-10, 11)], "footprint": [[-14, 11], [-6, 11], [-6, 16], [-14, 16]]}

    def fit(self, scale, count):
        return place_meadow(self.grid, self.land, self.surface, self.hamlet, self.garden, scale=scale, count=count)

    def test_deterministic_scaled_footprint_with_clear_route_and_released_assets(self):
        hamlet, garden = deepcopy(self.hamlet), deepcopy(self.garden)
        for scale, count in ((.8, 1), (1, 3), (1.4, 5)):
            with self.subTest(scale=scale, count=count):
                meadow = self.fit(scale, count)
                self.assertEqual(meadow, self.fit(scale, count))
                self.assertEqual(self.hamlet, hamlet)
                self.assertEqual(self.garden, garden)
                self.assertEqual(len(meadow["haystacks"]), count)
                plot = shapely.Polygon(meadow["footprint"])
                self.assertAlmostEqual(plot.area, 22 * 18 * scale**2)
                self.assertTrue(plot.disjoint(shapely.Polygon(self.house["footprint"])))
                self.assertTrue(plot.disjoint(shapely.Polygon(self.garden["footprint"])))
                self.assertTrue(plot.disjoint(shapely.LineString(self.road).buffer(2.45)))
                self.assertTrue(plot.disjoint(shapely.box(32, -55, 55, 55)))
                self.assertIn(meadow["gate"], meadow["path"])
                self.assertIn(meadow["connection"][::2], self.road)
                self.assertGreaterEqual(meadow["gateWidth"], 2.8)
                self.assertLessEqual(meadow["maxGradePercent"], 22)
                lane = shapely.LineString(np.asarray(meadow["path"])[:, [0, 2]]).buffer(PATH_HALF_WIDTH, cap_style="flat")
                for item in [*meadow["fences"], *meadow["haystacks"]]:
                    self.assertTrue(lane.disjoint(shapely.Polygon(item["footprint"])), item["node"])
                for item in meadow["haystacks"]:
                    self.assertTrue(plot.covers(shapely.Polygon(item["footprint"])))
                scene = Scene()
                add_meadow(scene, self.surface, meadow)
                self.assertEqual(sum(binding["path"] == HAYSTACK for binding in scene.bindings), count)
                self.assertEqual(sum(binding["path"] == FENCE for binding in scene.bindings), len(meadow["fences"]))
                self.assertIn(meadow["trackNode"], [node["name"] for node in scene.doc["nodes"]])

    def test_meadow_survives_omitting_the_optional_hamlet_and_garden(self):
        meadow = place_meadow(self.grid, self.land, self.surface, None, None, scale=1, count=2)
        self.assertIn(meadow["connection"][::2], self.road)
        self.assertEqual(len(meadow["haystacks"]), 2)

    def test_a_flooded_region_cannot_host_the_meadow(self):
        self.grid["water"][:] = True
        with self.assertRaisesRegex(ValueError, "No dry, walkable hay meadow"):
            self.fit(1, 3)
