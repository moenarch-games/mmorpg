"""Exercise the exported water bed checker with deliberate geometry corruption."""

from copy import deepcopy
import unittest

import numpy as np

from check_r077_water_bed import check_water_bed


class Scene:
    def __init__(self):
        # Two wet triangles, with one shared shoreline edge and open outer edges.
        self.geometry = {
            "Atlas water": np.array([[[0, 5, 0], [1, 5, 0], [1, 5, 1]],
                                     [[0, 5, 0], [1, 5, 1], [0, 5, 1]]], dtype=float),
            "Atlas water bed": np.array([[[0, 5, 0], [1, 4, 0], [1, 4, 1]],
                                         [[0, 5, 0], [1, 4, 1], [0, 5, 1]]], dtype=float),
            "Atlas relief": np.array([[[0, 5, 0], [0, 5, 1], [-1, 5, 0]]], dtype=float),
        }
        self.nodes = {name: index for index, name in enumerate(self.geometry)}
        self.doc = {"nodes": [{"name": name} for name in self.geometry]}

    def triangles(self, name):
        return self.geometry[name]


class WaterBedTest(unittest.TestCase):
    def setUp(self):
        self.scene = Scene()
        self.report = {"parameters": {"waterBedDepth": 1}}

    def check(self):
        return check_water_bed(self.scene, self.report)

    def test_valid_bed_and_zero_depth(self):
        self.assertEqual(self.check(), {"triangles": 2, "shoreEdges": 1, "maxDepth": 1.0})
        del self.scene.nodes["Atlas water bed"]
        self.report["parameters"]["waterBedDepth"] = 0
        self.assertEqual(self.check()["triangles"], 0)

    def test_rejects_unexpected_or_missing_bed(self):
        self.report["parameters"]["waterBedDepth"] = 0
        with self.assertRaisesRegex(ValueError, "Unexpected"):
            self.check()
        self.report["parameters"]["waterBedDepth"] = 1
        del self.scene.nodes["Atlas water bed"]
        with self.assertRaisesRegex(ValueError, "requires"):
            self.check()

    def test_rejects_footprint_and_depth_corruption(self):
        original = deepcopy(self.scene.geometry["Atlas water bed"])
        self.scene.geometry["Atlas water bed"][0, 1, 0] += .2
        with self.assertRaisesRegex(ValueError, "triangulation"):
            self.check()
        self.scene.geometry["Atlas water bed"] = original
        self.scene.geometry["Atlas water bed"][0, 1, 1] = 3
        with self.assertRaisesRegex(ValueError, "depth"):
            self.check()

    def test_rejects_shoreline_gap_and_flat_bed(self):
        self.scene.geometry["Atlas water bed"][0, 0, 1] -= .1
        self.scene.geometry["Atlas water bed"][1, 0, 1] -= .1
        with self.assertRaisesRegex(ValueError, "shoreline"):
            self.check()
        self.scene.geometry["Atlas water bed"] = self.scene.geometry["Atlas water"].copy()
        with self.assertRaisesRegex(ValueError, "interior"):
            self.check()
        self.scene.geometry["Atlas relief"][0, 0, 1] -= .1
        with self.assertRaisesRegex(ValueError, "relief"):
            self.check()

    def test_rejects_wrong_published_material_and_invalid_depth(self):
        node = self.scene.doc["nodes"][self.scene.nodes["Atlas water bed"]]
        node["extras"] = {"publishedScene": "wrong", "publishedMaterial": {}}
        with self.assertRaisesRegex(ValueError, "gravel"):
            self.check()
        for depth in (-1, 4, float("nan"), True):
            self.report["parameters"]["waterBedDepth"] = depth
            with self.assertRaisesRegex(ValueError, "waterBedDepth"):
                self.check()

    def test_requires_matching_depth_and_triangle_measurements(self):
        self.report["scene"] = {"waterBed": {"triangles": 2, "maxDepthMetres": 1.0}}
        self.check()
        self.report["scene"]["waterBed"]["maxDepthMetres"] = .9
        with self.assertRaisesRegex(ValueError, "measurements"):
            self.check()
        self.report["scene"] = {}
        with self.assertRaisesRegex(ValueError, "measurements"):
            self.check()


if __name__ == "__main__":
    unittest.main()
