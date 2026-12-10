"""Fit real-size planted beds and verify the assembled garden keeps one open gate."""

from copy import deepcopy
import unittest

import numpy as np
import shapely

from check_r077_garden import check_gate
from check_r077_hamlet import check_access
from r077_garden import BED, add_garden, place_garden
from r077_glb import Scene
from r077_surface import Surface


class KitchenGardenTest(unittest.TestCase):
    def setUp(self):
        axis = np.arange(-43.75, 43.76, 2.5)
        x, z = np.meshgrid(axis, axis)
        grid = {"x": axis, "z": axis, "cell": 2.5, "height": 300 + 0.02 * x + 0.015 * z,
                "water": x > 28, "mask": np.ones_like(x, dtype=bool),
                "rings": [[[-45, -45], [45, -45], [45, 45], [-45, 45]]]}
        track = [[x, -15] for x in range(-35, 36)]
        land = {"lanes": [track], "sites": [{"x": -33, "z": 4, "radius": 4}],
                "district": {"town": {"clearings": []}, "cave": {"clearings": []}}}
        surface = Surface(grid, None)

        def xyz(x, z):
            return [x, float(surface.height_at(x, z)), z]

        root, middle = xyz(-12, -15), xyz(-12, 4)
        house_walk = [root, middle, xyz(0, 4), xyz(0, 3.3)]
        self.hamlet = {"connection": root, "paths": [house_walk[:2], house_walk[1:]], "fences": [],
                       "maxGradePercent": 2.0,
                       "structures": [{"id": "house-01", "kind": "house", "position": xyz(0, 0), "yaw": 0.0,
                                       "footprint": [[-3, -3], [3, -3], [3, 3], [-3, 3]],
                                       "approach": house_walk[-1], "walkFromRoad": house_walk}]}
        self.track = [[xyz(*point) for point in track]]
        self.args = grid, land, surface

    def test_bed_count_changes_baked_placements_without_changing_the_hamlet(self):
        unchanged = deepcopy(self.hamlet)
        previous_area = 0
        for beds in (2, 4, 6):
            with self.subTest(beds=beds):
                garden = place_garden(*self.args, self.hamlet, beds)
                self.assertEqual(garden, place_garden(*self.args, self.hamlet, beds))
                self.assertEqual(self.hamlet, unchanged)
                self.assertEqual(garden["house"], "house-01")
                self.assertEqual(len(garden["beds"]), beds)
                plot = shapely.Polygon(garden["footprint"])
                self.assertGreater(plot.area, previous_area)
                previous_area = plot.area
                self.assertTrue(plot.disjoint(shapely.Polygon(self.hamlet["structures"][0]["footprint"])))
                self.assertIn(garden["gate"], garden["path"])
                check_access({**self.hamlet, "structures": [*self.hamlet["structures"], garden],
                              "paths": [*self.hamlet["paths"], garden["path"]],
                              "maxGradePercent": max(self.hamlet["maxGradePercent"], garden["maxGradePercent"])}, self.track)
                scene = Scene()
                add_garden(scene, self.args[-1], garden)
                self.assertEqual(sum(binding["path"] == BED for binding in scene.bindings), beds)
                self.assertIn(garden["soilNode"], [node["name"] for node in scene.doc["nodes"]])
                rebuilt = Scene()
                add_garden(rebuilt, self.args[-1], garden, "rebuilt")
                new_bed = BED.replace("settlement.props/scenes", "settlement.props.vegetable-bed/scenes")
                self.assertEqual(sum(binding["path"] == new_bed for binding in rebuilt.bindings), beds)
                self.assertFalse(any(binding["path"] == BED for binding in rebuilt.bindings))

    def test_no_garden_can_be_fitted_without_a_house(self):
        with self.assertRaisesRegex(ValueError, "at least one fitted hamlet house"):
            place_garden(*self.args, None, 4)

    def test_gate_verifier_rejects_an_extra_gap_or_a_blocked_gate(self):
        plot = shapely.box(-3, -3, 3, 3)
        corners = [[(-3, 3), (-3, -3), (3, -3), (3, 3)], [(-3, 3), (-.94, 3)], [(.94, 3), (3, 3)]]
        fences = [shapely.LineString(edge).buffer(.08, cap_style="flat") for edge in corners]
        path = shapely.LineString([(0, 4), (0, 2)])
        check_gate(plot, (0, 3), 1.88, fences, path)
        with self.assertRaisesRegex(ValueError, "open away from its gate"):
            check_gate(plot, (0, 3), 1.88, fences[:-1], path)
        closed = shapely.LineString([(-.94, 3), (.94, 3)]).buffer(.08)
        with self.assertRaisesRegex(ValueError, "blocks its walking gate"):
            check_gate(plot, (0, 3), 1.88, [*fences, closed], path)
