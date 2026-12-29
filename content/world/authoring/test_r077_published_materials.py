"""Known-answer and corruption checks for the independent material projection audit."""

import unittest

import numpy as np

from check_r077_district import ReviewMesh
from check_r077_models import _check_bound_materials, _material


class PublishedTerrainMaterialTests(unittest.TestCase):
    def setUp(self):
        # A translated triangle, projected on the world X/Z plane at one repeat per 2 m.
        self.positions = np.array([[0, 3, 0], [1, 4, 0], [0, 3, 1]], dtype="<f4")
        self.uv = np.array([[4, -1], [4.5, -1], [4, -0.5]], dtype="<f4")
        self.node = {"name": "ground", "mesh": 0, "extras": {
            "publishedMaterial": {"tileMetres": 2, "projection": "world-xz"}}}
        self.scene = object.__new__(ReviewMesh)
        primitive = {"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}
        self.scene.doc = {
            "meshes": [{"primitives": [primitive]}],
            "accessors": [{"bufferView": i, "count": 3, "componentType": 5126} for i in range(2)],
            "bufferViews": [{}, {"byteOffset": self.positions.nbytes}],
            "materials": [{"normalTexture": {"index": 0, "scale": 0.75}}],
            "textures": [{"source": 0, "sampler": 0}],
            "samplers": [{"wrapS": 10497, "wrapT": 10497}],
        }
        self.signature = _material(self.scene.doc, primitive, ["normal image digest"])
        self.matrix = np.eye(4)
        self.matrix[:3, 3] = [8, 1, -2]

    def check(self, sampling=None):
        self.scene.binary = self.positions.tobytes() + self.uv.tobytes()
        _check_bound_materials(self.scene, [self.node], {id(self.node): self.matrix},
                               ["normal image digest"], self.signature, 2, sampling)

    def test_world_projection_matches_the_measured_repeat_distance(self):
        self.check()
        self.uv[0] = [0, 0]
        with self.assertRaisesRegex(ValueError, "UVs"):
            self.check()

    def test_viewer_sampling_settings_match_the_published_descriptor(self):
        declared = {"stochastic": "hex", "rotation": "free", "macroMetres": 9}
        self.node["extras"]["publishedMaterial"]["sampling"] = dict(declared)
        self.check(declared)
        self.node["extras"]["publishedMaterial"]["sampling"]["rotation"] = "none"
        with self.assertRaisesRegex(ValueError, "published terrain sampling"):
            self.check(declared)

    def test_sampler_and_normal_scale_survive_composition(self):
        self.scene.doc["samplers"][0]["wrapT"] = 33071
        with self.assertRaisesRegex(ValueError, "Different published terrain material"):
            self.check()
        self.scene.doc["samplers"][0]["wrapT"] = 10497
        self.scene.doc["materials"][0]["normalTexture"]["scale"] = 0.5
        with self.assertRaisesRegex(ValueError, "Different published terrain material"):
            self.check()
