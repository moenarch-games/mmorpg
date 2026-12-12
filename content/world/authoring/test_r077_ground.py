"""Published ground groups keep the terrain geometry and smooth normals across their join."""

import unittest

import numpy as np

from r077_glb import Scene
from r077_surface import Surface


class GroundTests(unittest.TestCase):
    def test_quarry_and_forest_share_original_vertices_and_normals(self):
        grid = {"cell": 10.0, "x": np.array([5.0, 15.0]), "z": np.array([5.0]), "height": np.zeros((1, 2))}
        surface = Surface(grid, np.array([[1, 2]]))
        vertices = np.array([[0, 0, 0], [10, 0, 0], [10, 1, 10], [0, 2, 10], [20, 5, 0], [20, 7, 10]], dtype=float)
        faces = np.array([[0, 3, 2], [0, 2, 1], [1, 2, 5], [1, 5, 4]])
        scene = Scene()
        surface.add_dry_ground(scene, vertices, faces, np.full_like(vertices, 0.6))
        self.assertEqual([(binding["node"], binding["path"].split(".")[-2].split("/")[0]) for binding in scene.bindings],
                         [("Quarry gravel floors", "gravel"), ("Atlas relief", "forest")])

        def data(accessor_id):
            accessor = scene.doc["accessors"][accessor_id]
            view = scene.doc["bufferViews"][accessor["bufferView"]]
            return np.frombuffer(scene.binary, dtype="<f4", count=accessor["count"] * 3,
                                 offset=view["byteOffset"]).reshape(-1, 3)

        overlay, base = [mesh["primitives"][0]["attributes"] for mesh in scene.doc["meshes"]]
        overlay_positions, base_positions = data(overlay["POSITION"]), data(base["POSITION"])
        overlay_normals, base_normals = data(overlay["NORMAL"]), data(base["NORMAL"])
        seam = vertices[[1, 2]]
        np.testing.assert_array_equal(base_positions[base_positions[:, 0] == 10], seam)
        np.testing.assert_allclose(overlay_positions[overlay_positions[:, 0] == 10], seam + [0, 0.018, 0])
        np.testing.assert_array_equal(base_normals[base_positions[:, 0] == 10], overlay_normals[overlay_positions[:, 0] == 10])
        alpha_ref = scene.doc["accessors"][overlay["COLOR_0"]]
        alpha_view = scene.doc["bufferViews"][alpha_ref["bufferView"]]
        alpha = np.frombuffer(scene.binary, dtype="<u2", count=alpha_ref["count"] * 4,
                              offset=alpha_view["byteOffset"]).reshape(-1, 4)[:, 3]
        self.assertTrue(np.any((alpha > 0) & (alpha < 65535)))
        self.assertGreater(alpha[overlay_positions[:, 0] == 20].min(), alpha[overlay_positions[:, 0] == 10].max())
