"""Corrupt exported grass settings while keeping independently specified model footprints."""

from types import SimpleNamespace
import unittest
from unittest.mock import patch

import numpy as np
import shapely

from check_r077_foliage import check_meadow


class MeadowEvidenceTest(unittest.TestCase):
    def setUp(self):
        key = "greyhaven-meadow.kit.grass-tall"
        name = f"Meadow verge / {key} / 0,0"
        self.scene = SimpleNamespace(nodes={name: 0}, doc={"nodes": [{"extras": {"publishedScene": f"scenes/{key}/lod1.gltf"}}]})
        self.profile = {"grassMix": "tall", "grassPatchScale": 1.0, "flowersEnabled": False}
        self.report = {"parameters": {"groundcover": self.profile}, "scene": {"vergePatchesByAsset": {key: 1}}}
        self.plot = shapely.box(-2, -2, 2, 2)
        self.patch = shapely.box(-0.3, -0.3, 0.3, 0.3)
        rows = [(np.identity(4), self.patch)]
        self.enterContext(patch("check_r077_foliage.groundcover_instances", return_value=rows))

    def test_true_size_and_family_pass(self):
        self.assertIn("1 meadow", check_meadow(self.scene, self.report, self.plot, shapely.STRtree([])))

    def test_wrong_size_or_family(self):
        for key, value in [("grassMix", "short"), ("grassPatchScale", 0.5)]:
            with self.subTest(key=key), patch.dict(self.profile, {key: value}), self.assertRaises(ValueError):
                check_meadow(self.scene, self.report, self.plot, shapely.STRtree([]))

    def test_intersecting_exported_geometry(self):
        with self.assertRaisesRegex(ValueError, "protected surface"):
            check_meadow(self.scene, self.report, self.plot, shapely.STRtree([self.patch]))
