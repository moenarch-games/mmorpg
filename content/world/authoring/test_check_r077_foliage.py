"""Corrupt exported grass settings while keeping independently specified model footprints."""

from base64 import b64encode
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import numpy as np
import shapely

from check_r077_foliage import check_grass_field, check_hillside_overlay, check_meadow


class MeadowEvidenceTest(unittest.TestCase):
    def setUp(self):
        key = "greyhaven-meadow.kit.flowers-white"
        name = f"Meadow verge / {key} / 0,0"
        self.scene = SimpleNamespace(nodes={name: 0}, doc={"nodes": [{"extras": {"publishedScene": f"scenes/{key}/lod1.gltf"}}]})
        self.profile = {"grassMix": "tall", "grassPatchScale": 1.0, "flowersEnabled": True}
        self.report = {"parameters": {"groundcover": self.profile}, "scene": {"vergePatchesByAsset": {key: 1}}}
        self.plot = shapely.box(-2, -2, 2, 2)
        self.patch = shapely.box(-0.3, -0.3, 0.3, 0.3)
        rows = [(np.identity(4), self.patch)]
        self.enterContext(patch("check_r077_foliage.groundcover_instances", return_value=rows))

    def test_true_size_and_family_pass(self):
        self.assertIn("1 flower", check_meadow(self.scene, self.report, self.plot, shapely.STRtree([])))

    def test_wrong_size_or_family(self):
        for key, value in [("flowersEnabled", False), ("grassPatchScale", 0.5)]:
            with self.subTest(key=key), patch.dict(self.profile, {key: value}), self.assertRaises(ValueError):
                check_meadow(self.scene, self.report, self.plot, shapely.STRtree([]))

    def test_intersecting_exported_geometry(self):
        with self.assertRaisesRegex(ValueError, "protected surface"):
            check_meadow(self.scene, self.report, self.plot, shapely.STRtree([self.patch]))

    def test_rejects_grass_asset_even_with_renamed_node(self):
        self.scene.doc["nodes"].append({"extras": {"publishedScene": "scenes/greyhaven-meadow.kit.grass-short/lod1.gltf"}})
        with self.assertRaisesRegex(ValueError, "Legacy grass mesh"):
            check_meadow(self.scene, self.report, self.plot, shapely.STRtree([]))


class GrassFieldEvidenceTest(unittest.TestCase):
    def setUp(self):
        self.cover = np.zeros((21, 21, 4), dtype=np.uint8)
        self.cover[10, 10, 1] = 229
        self.height = np.full((21, 21), 1.5, dtype="<f4")
        self.field = {"version": 1, "species": ["short", "tall", "clump", "dry"], "patchScale": 1, "tiles": []}
        self.report = {"parameters": {"groundcover": {"grassMix": "tall"}},
                       "scene": {"vergePatchesByAsset": {}, "grassSamplesBySpecies": {"tall": 1}, "grassFieldTiles": 1}}
        self.terrain = {"origin": [250, 250], "step": 500, "heights": np.full((2, 2), 150),
                        "cornerHeights": np.full((3, 3), 150)}
        self.obstacles = shapely.STRtree([])

    def verify(self):
        self.field["tiles"] = [{"x": 0, "z": 0, "size": 10, "samples": 21,
                                "coverage": b64encode(self.cover.tobytes()), "heights": b64encode(self.height.tobytes())}]
        return check_grass_field(self.field, self.report, self.terrain, shapely.box(-1, -1, 11, 11), self.obstacles)

    def test_analytic_flat_field(self):
        self.assertIn("1 grass tiles", self.verify())

    def test_independent_meadow_counts_preserve_verge_budget_and_mix(self):
        self.field["meadowSamplesBySpecies"] = {"short": 2}
        self.report["scene"]["meadowSamplesBySpecies"] = {"short": 2}
        self.report["scene"]["grassSamplesBySpecies"]["short"] = 2
        self.report["parameters"]["meadowBudget"] = 1
        self.cover[8, 8, 0] = 100
        self.verify()
        self.report["scene"]["grassSamplesBySpecies"]["short"] = 3
        with self.assertRaisesRegex(ValueError, "budget"):
            self.verify()
        self.report["parameters"]["meadowBudget"] = 4
        with self.assertRaisesRegex(ValueError, "species mix"):
            self.verify()
        self.report["scene"]["grassSamplesBySpecies"]["short"] = 2
        self.field["meadowSamplesBySpecies"]["short"] = 3
        with self.assertRaisesRegex(ValueError, "receipt"):
            self.verify()

    def test_corrupted_height(self):
        self.height[3, 7] = 2
        with self.assertRaisesRegex(ValueError, "height"):
            self.verify()

    def test_woodland_sources_require_a_matching_active_setting_and_budget(self):
        population = {"tall": 1}
        self.field["woodlandSamplesBySpecies"] = population
        self.report["scene"]["woodlandSamplesBySpecies"] = population
        with self.assertRaisesRegex(ValueError, "grass cover setting"):
            self.verify()
        self.report["parameters"]["groundcover"]["woodlandGrassCover"] = 100
        self.report["parameters"]["meadowBudget"] = 0
        self.verify()
        self.field["woodlandSamplesBySpecies"] = {"tall": 2}
        with self.assertRaisesRegex(ValueError, "receipt"):
            self.verify()
        self.report["scene"]["woodlandSamplesBySpecies"] = self.field["woodlandSamplesBySpecies"]
        with self.assertRaisesRegex(ValueError, "budget"):
            self.verify()

    def test_wrong_species_channel(self):
        self.cover[5, 6, 3] = 63
        with self.assertRaisesRegex(ValueError, "channels"):
            self.verify()

    def test_hillside_budget_accounts_for_grass_density(self):
        population = {"tall": 2}
        self.field["hillsideSamplesBySpecies"] = population
        self.report["scene"]["hillsideSamplesBySpecies"] = population
        self.report["scene"]["grassSamplesBySpecies"] = population.copy()
        self.report["parameters"].update(meadowBudget=0)
        self.report["parameters"]["groundcover"].update(hillsideGrassCover=1, grassDensity=0.01)
        with self.assertRaisesRegex(ValueError, "budget"):
            self.verify()
        self.report["parameters"]["groundcover"]["grassDensity"] = 0.1
        self.verify()

    def test_unmatched_tile_boundary(self):
        self.cover[0, 3, 1] = 52
        with self.assertRaisesRegex(ValueError, "tile edge"):
            self.verify()

    def test_coverage_on_protected_surface(self):
        self.obstacles = shapely.STRtree([shapely.box(4, 4, 6, 6)])
        with self.assertRaisesRegex(ValueError, "protected surface"):
            self.verify()


class HillsideSurfaceEvidenceTest(unittest.TestCase):
    def test_actual_face_must_fit_the_dry_opening_and_route_corridor(self):
        triangles = np.array([[[40., 0, 40], [40, 0, 42], [42, 0, 40]]])
        report = {"scene": {"hillsideSamplesBySpecies": {"short": 1}}, "sites": []}
        binding = {"publishedScene": "scenery/greyhaven.terrain/scenes/greyhaven.terrain.grass/default.gltf"}
        scene = SimpleNamespace(nodes={"Hillside grass openings": 0}, doc={"nodes": [{"extras": binding}]},
                                triangles=lambda name: triangles)
        route = [[0, 0, 0], [0, 0, 100]]
        district = {"town": {"x": 3, "z": 4, "square": {"radius": 4}},
                    "cave": {"path": route, "summitPath": route, "terrainCutout": [[1, 1], [1, 2], [2, 1]]}}
        region = shapely.box(0, 0, 100, 100)

        def verify(obstacles=()):
            return check_hillside_overlay(scene, report, district, [route], region, shapely.STRtree(obstacles))

        self.assertIn("1 distant grass faces", verify())
        with self.assertRaisesRegex(ValueError, "protected surface"):
            verify([shapely.box(39.8, 39.8, 40.2, 40.2)])
        triangles[0, 1, 1] = 2
        with self.assertRaisesRegex(ValueError, "steep terrain face"):
            verify()
        triangles[0, 1, 1] = 0
        triangles[0, :, 0] -= 20
        with self.assertRaisesRegex(ValueError, "route corridor"):
            verify()
