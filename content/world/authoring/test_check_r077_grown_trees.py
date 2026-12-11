"""Exercise receipt, transform and baked crown corruption detection."""

import json
from pathlib import Path
import tempfile
import unittest

import numpy as np
import shapely

from check_r077_district import ReviewMesh, check_old_growth_detail
from check_r077_grown_trees import check_grown_trees


class Scene:
    _transform = staticmethod(ReviewMesh._transform)

    def __init__(self):
        self.nodes = {"Grown oak / lod1 / 0,0": 0}
        self.doc = {"nodes": [{"extras": {"publishedScene": PATH}, "children": [1]},
                               {"mesh": 0}],
                    "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}]}
        self.matrix = np.identity(4)
        self.vertices = np.array([[0, 0, 0], [1, 0, 0], [0, 1, 1]])

    def _named_branch(self, name):
        yield self.doc["nodes"][1], np.identity(4)

    def _instances(self, node):
        yield self.matrix

    def _values(self, index, dimension):
        return self.vertices


PATH = "scenery/greyhaven-trees.kit/scenes/greyhaven-trees.kit.oak/lod1.gltf"


class GrownTreesCheck(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        file = Path(self.tmp.name) / PATH
        file.parent.mkdir(parents=True)
        file.write_text(json.dumps({"scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}]}))
        self.scene = Scene()
        self.item = {"species": "oak", "model": "greyhaven-trees.kit.oak", "path": PATH,
                     "position": [0, 0, 0], "yaw": 0, "scale": [1, 1, 1], "inspectionStand": False}
        self.report = {"scene": {"grownTrees": [self.item], "treesByType": {"Grown oak": 1}}}
        self.region = shapely.box(-10, -10, 10, 10)
        self.obstacles = shapely.STRtree([])

    def check(self):
        return check_grown_trees(self.scene, self.report, self.region, self.obstacles, self.tmp.name)

    def test_receipt_matches_scene(self):
        self.assertIn("1 grown trees", self.check())

    def test_route_detail_must_match_exported_path_and_fit_budget(self):
        routes = shapely.LineString([(-10, 8), (10, 8)])
        self.item["routeDetail"] = {"distance": 8.3, "habitat": "Dry or exposed woodland"}
        self.report["parameters"] = {"broadleafDetailBudget": 1}

        def check():
            return check_grown_trees(self.scene, self.report, self.region, self.obstacles, self.tmp.name, routes=routes)

        self.assertIn("1 broadleaf upgrades", check())
        self.item["routeDetail"]["distance"] = 9
        with self.assertRaisesRegex(ValueError, "disagrees with exported paths"):
            check()
        self.item["routeDetail"]["distance"] = 8.3
        self.report["parameters"]["broadleafDetailBudget"] = 0
        with self.assertRaisesRegex(ValueError, "route detail budget"):
            check()

    def test_woodland_mesh_level_is_checked_against_routes_and_counts(self):
        routes = shapely.LineString([(-10, 90), (10, 90)])
        self.report["parameters"] = {"grownWoodlandCover": 100}
        self.report["scene"]["grownWoodlandByLod"] = {"lod1": 1}
        self.item["woodlandLod"] = "lod1"

        def check(walk):
            return check_grown_trees(self.scene, self.report, self.region, self.obstacles, self.tmp.name, routes=walk)

        with self.assertRaisesRegex(ValueError, "exceeds the detailed reach"):
            check(routes)
        self.item["woodlandLod"] = "lod2"
        path = PATH.replace("lod1.gltf", "lod2.gltf")
        self.item["path"] = path
        with self.assertRaisesRegex(ValueError, "counts disagree"):
            check(routes)
        self.report["scene"]["grownWoodlandByLod"] = {"lod2": 1}
        with self.assertRaisesRegex(ValueError, "inside the detailed reach"):
            check(shapely.LineString([(-10, 30), (10, 30)]))
        file = Path(self.tmp.name) / path
        file.write_text((Path(self.tmp.name) / PATH).read_text())
        self.scene.nodes = {"Grown oak / lod2 / 0,0": 0}
        self.scene.doc["nodes"][0]["extras"]["publishedScene"] = path
        self.assertIn("1 woodland replacements", check(routes))

    def test_old_growth_validator_reads_actual_crown_and_route(self):
        self.scene.nodes = {"Old-growth ancient-oak / lod1 / 0,0": 0}
        self.scene.doc["nodes"][0]["extras"]["publishedScene"] = (
            "scenery/greyhaven-old-growth.kit/scenes/greyhaven-old-growth.kit.ancient-oak/lod1.gltf"
        )
        report = {"scene": {"oldGrowthDetailBySpecies": {"ancient-oak": 1}},
                  "parameters": {"oldGrowthDetailReach": 5}}
        routes = shapely.LineString([(-4, 4), (4, 4)])

        def check():
            return check_old_growth_detail(self.scene, report, routes, self.region, self.obstacles)

        self.assertEqual(check(), 1)
        report["scene"]["oldGrowthDetailBySpecies"]["ancient-oak"] = 2
        with self.assertRaisesRegex(ValueError, "counts differ"):
            check()
        report["scene"]["oldGrowthDetailBySpecies"]["ancient-oak"] = 1
        report["parameters"]["oldGrowthDetailReach"] = 3
        with self.assertRaisesRegex(ValueError, "exceeds the old-growth reach"):
            check()
        report["parameters"]["oldGrowthDetailReach"] = 5
        self.obstacles = shapely.STRtree([shapely.box(0.7, -0.5, 1.5, 1.5)])
        with self.assertRaisesRegex(ValueError, "crown intersects"):
            check()

    def test_pine_and_broadleaf_reports_are_checked_against_their_batches(self):
        scene = self.scene
        scene.nodes["Grown conifer spruce / default / 0,0"] = len(scene.doc["nodes"])
        model = "greyhaven-pines.kit.spruce"
        path = f"scenery/greyhaven-pines.kit/scenes/{model}/default.gltf"
        scene.doc["nodes"].append({"extras": {"publishedScene": path}, "children": [1]})
        pine = {"species": "spruce", "model": model, "path": path, "position": [0, 0, 0],
                "yaw": 0, "scale": [1, 1, 1], "lod": "default", "routeDistance": 12, "crownRadius": 7}
        self.report["scene"]["grownConifers"] = [pine]
        self.report["scene"]["treesByType"]["Grown conifer spruce"] = 1
        self.report["parameters"] = {"coniferDetailBudget": 1}
        self.assertIn("1 grown trees", self.check())
        self.assertIn("1 grown conifers", check_grown_trees(scene, self.report, self.region, self.obstacles, None, conifers=True))
        pine["routeDistance"] = 8
        with self.assertRaisesRegex(ValueError, "receipt"):
            check_grown_trees(scene, self.report, self.region, self.obstacles, None, conifers=True)

    def test_bare_mode_checks_geometry_and_counts_without_published_bundle(self):
        def check():
            return check_grown_trees(self.scene, self.report, self.region, self.obstacles, None)
        self.assertIn("instance counts and baked crown clearances", check())
        self.scene.vertices[1, 0] = 12
        with self.assertRaisesRegex(ValueError, "protected surface"):
            check()
        self.scene.vertices[1, 0] = 1
        self.report["scene"]["treesByType"]["Grown oak"] = 2
        with self.assertRaisesRegex(ValueError, "counts"):
            check()

    def test_transform_and_source_corruption_fail(self):
        self.scene.matrix[0, 3] = 2
        with self.assertRaisesRegex(ValueError, "transform"):
            self.check()
        self.scene.matrix[0, 3] = 0
        self.scene.doc["nodes"][0]["extras"]["publishedScene"] = "wrong"
        with self.assertRaisesRegex(ValueError, "published asset"):
            self.check()

    def test_actual_geometry_intersection_fails(self):
        self.scene.vertices[1, 0] = 12
        with self.assertRaisesRegex(ValueError, "protected surface"):
            self.check()

    def test_partial_crown_over_meadow_fails_even_with_stem_outside(self):
        self.report["scene"]["hayMeadow"] = {"footprint": [[2, -1], [3, -1], [3, 1], [2, 1]]}
        self.check()
        self.scene.vertices[1, 0] = 2.5
        with self.assertRaisesRegex(ValueError, "over the hay meadow"):
            self.check()

    def test_duplicate_stem_and_collapsed_scale_fail(self):
        self.report["scene"]["grownTrees"].append(dict(self.item, yaw=1.5))
        with self.assertRaisesRegex(ValueError, "same stem"):
            self.check()
        self.report["scene"]["grownTrees"].pop()
        self.item["scale"] = [1, 0, 1]
        with self.assertRaisesRegex(ValueError, "transform"):
            self.check()

    def test_feature_must_exist_and_claim_must_fit_budget(self):
        self.item["settlementFeatures"] = ["hamlet"]
        with self.assertRaisesRegex(ValueError, "occupied place"):
            self.check()
        self.report["scene"]["hamlet"] = {"structures": [{"id": "house-01"}]}
        with self.assertRaisesRegex(ValueError, "budget"):
            self.check()
        self.report["parameters"] = {"settlementTreeBudget": 1}
        self.check()

    def test_receipt_species_and_count_corruption_fail(self):
        self.item["species"] = "beech"
        with self.assertRaisesRegex(ValueError, "receipt"):
            self.check()
        self.item["species"] = "oak"
        self.report["scene"]["treesByType"]["Grown oak"] = 2
        with self.assertRaisesRegex(ValueError, "counts"):
            self.check()


if __name__ == "__main__":
    unittest.main()
