"""Exercise alder receipt, exported habitat, and geometry corruption detection."""

import json
from pathlib import Path
import tempfile
import unittest

import shapely

from check_r077_alders import check_alders
from test_check_r077_grown_trees import Scene


PATH = "scenery/greyhaven-trees.kit/scenes/greyhaven-trees.kit.alder/lod1.gltf"


class AlderCheck(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        asset = Path(self.tmp.name) / PATH
        asset.parent.mkdir(parents=True)
        asset.write_text(json.dumps({"scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}]}))
        self.scene = Scene()
        self.scene.nodes = {"Riparian alder alder / lod1 / 0,0": 0}
        self.scene.doc["nodes"][0]["extras"]["publishedScene"] = PATH
        self.item = {"model": "greyhaven-trees.kit.alder", "path": PATH,
                     "position": [0, 0, 0], "yaw": 0, "scale": [1, 1, 1], "unscaledHeight": 1.0}
        self.report = {"parameters": {"alderCover": 50}, "scene": {"riparianAlders": [self.item]}}
        self.region = shapely.box(-10, -10, 10, 10)
        self.obstacles = shapely.STRtree([])
        self.water = shapely.box(-5, 5, 5, 8)

    def check(self):
        return check_alders(self.scene, self.report, self.region, self.obstacles, self.tmp.name, water=self.water)

    def test_receipt_matches_scene(self):
        self.assertIn("1 riparian alders", self.check())

    def test_receipt_and_actual_instances_must_agree(self):
        self.scene.matrix[0, 3] = 2
        with self.assertRaisesRegex(ValueError, "transform"):
            self.check()
        self.scene.matrix[0, 3] = 0
        self.report["scene"]["riparianAlders"].append(dict(self.item, position=[2, 0, 2]))
        with self.assertRaisesRegex(ValueError, "instance count"):
            self.check()

    def test_exported_bank_and_crown_clearance_are_required(self):
        self.water = shapely.box(40, 40, 45, 45)
        with self.assertRaisesRegex(ValueError, "bank habitat"):
            self.check()
        self.water = shapely.box(-1, -1, 1, 1)
        with self.assertRaisesRegex(ValueError, "bank habitat"):
            self.check()
        self.water = shapely.box(-5, 5, 5, 8)
        self.obstacles = shapely.STRtree([shapely.box(.7, -.5, 1.5, 1.5)])
        with self.assertRaisesRegex(ValueError, "crown intersects"):
            self.check()

    def test_disabled_cover_and_bad_asset_are_rejected(self):
        self.report["parameters"]["alderCover"] = 0
        with self.assertRaisesRegex(ValueError, "zero alder cover"):
            self.check()
        self.report["parameters"]["alderCover"] = 50
        self.item["path"] = self.item["path"].replace("lod1", "lod2")
        with self.assertRaisesRegex(ValueError, "receipt"):
            self.check()

    def test_wind_height_comes_from_the_baked_mesh(self):
        self.item["unscaledHeight"] = 2
        with self.assertRaisesRegex(ValueError, "wind height"):
            self.check()


if __name__ == "__main__":
    unittest.main()
